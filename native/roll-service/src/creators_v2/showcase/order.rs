//! Seed-stable shuffled traversal and page tokens for the creator showcase
//! (#6867). One seed fixes the order of every eligible creator; a page token
//! records the seed and how far through that order the previous page got, so
//! paging with one seed reaches each creator once before the token runs out.

use crate::ApiError;
use sha2::{Digest, Sha256};

/// Where one page starts within a seeded traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cursor {
    pub seed: u32,
    // Keyset conversion is owned by #7606 (creator list/detail paging).
    pub offset: usize,
}

const TOKEN_PREFIX: &str = "v1.";

/// Stable per-seed sort key for a creator: the same seed and creator key
/// always give the same position, and a different seed reorders creators.
pub(super) fn shuffle_key(seed: u32, creator_key: &str) -> u64 {
    let digest = Sha256::digest(format!("{seed}:{creator_key}").as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(bytes)
}

/// Stable per-seed tie key for ranked issues within one creator scene (#7224):
/// equal-rated issues vary across seeds but stay deterministic within one.
pub(super) fn issue_tie_key(seed: u32, issue_id: i64) -> u64 {
    shuffle_key(seed, &format!("issue:{issue_id}"))
}

/// First-page seed for one reader on one reader-local day (#7517): SHA-256 of
/// `"{user_id}:{local_date}"`, first four bytes big-endian. The same reader and
/// day always repeat the exhibition across requests and reloads; a new day or
/// another reader reorders it. A page token still carries its own seed, so
/// paging never crosses exhibitions.
pub(super) fn daily_seed(user_id: i32, local_date: &str) -> u32 {
    let digest = Sha256::digest(format!("{user_id}:{local_date}").as_bytes());
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&digest[..4]);
    u32::from_be_bytes(bytes)
}

/// Order every pool's rated issues for one seed (#7224): personal rating stays
/// primary, so a lower-rated issue never outranks a higher-rated usable one.
/// Equal ratings break on the seeded tie key, then issue id for collisions.
pub(super) fn order_pool_issues(
    pools: &mut [super::CreatorPool],
    ratings: &std::collections::HashMap<i64, f64>,
    seed: u32,
) {
    for pool in pools {
        pool.rated_issue_ids.sort_by(|a, b| {
            ratings
                .get(b)
                .copied()
                .partial_cmp(&ratings.get(a).copied())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| issue_tie_key(seed, *a).cmp(&issue_tie_key(seed, *b)))
                .then_with(|| a.cmp(b))
        });
    }
}

pub(super) fn encode(cursor: Cursor) -> String {
    format!("{TOKEN_PREFIX}{}.{}", cursor.seed, cursor.offset)
}

fn digits(value: &str) -> Option<&str> {
    (!value.is_empty() && value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit()))
        .then_some(value)
}

fn decode(token: &str) -> Option<Cursor> {
    let (seed, offset) = token.strip_prefix(TOKEN_PREFIX)?.split_once('.')?;
    Some(Cursor {
        seed: digits(seed)?.parse().ok()?,
        offset: digits(offset)?.parse().ok()?,
    })
}

/// Resolve the requested page. A page token carries its own seed; a `seed`
/// sent with it must match. With neither, `fresh` picks a new seed.
pub(super) fn resolve(
    seed: Option<u32>,
    page_token: Option<&str>,
    fresh: impl FnOnce() -> u32,
) -> Result<Cursor, ApiError> {
    match page_token.map(str::trim).filter(|token| !token.is_empty()) {
        Some(token) => {
            let cursor =
                decode(token).ok_or_else(|| super::super::bad_request("Invalid page_token"))?;
            if seed.is_some_and(|seed| seed != cursor.seed) {
                return Err(super::super::bad_request(
                    "page_token belongs to a different seed",
                ));
            }
            Ok(cursor)
        }
        None => Ok(Cursor {
            seed: seed.unwrap_or_else(fresh),
            offset: 0,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_trip_and_reject_malformed_input() {
        let cursor = Cursor {
            seed: 42,
            offset: 7,
        };
        assert_eq!(decode(&encode(cursor)), Some(cursor));
        for bad in [
            "", "v1.", "v1.42", "v1.42.", "v1..7", "v2.42.7", "v1.-1.7", "v1.4x.7",
        ] {
            assert_eq!(decode(bad), None, "{bad}");
        }
        assert_eq!(decode("v1.99999999999.0"), None, "seed beyond u32");
    }

    #[test]
    fn resolve_uses_the_token_seed_and_rejects_a_mismatch() {
        let token = encode(Cursor { seed: 9, offset: 3 });
        let fresh = || panic!("a token never needs a fresh seed");
        assert_eq!(resolve(None, Some(&token), fresh).unwrap().offset, 3);
        assert!(resolve(Some(10), Some(&token), || 0).is_err());
        assert!(resolve(None, Some("nope"), || 0).is_err());
        assert_eq!(
            resolve(Some(5), None, || 0).unwrap(),
            Cursor { seed: 5, offset: 0 }
        );
        assert_eq!(resolve(None, Some("  "), || 77).unwrap().seed, 77);
    }

    #[test]
    fn shuffle_is_stable_per_seed_and_varies_across_seeds() {
        let keys: Vec<String> = (1..=20).map(|id| format!("creator:{id}")).collect();
        let order = |seed: u32| {
            let mut sorted = keys.clone();
            sorted.sort_by_cached_key(|key| (shuffle_key(seed, key), key.clone()));
            sorted
        };
        let seeds: Vec<u32> = (0..16).collect();
        let orders: Vec<Vec<String>> = seeds.iter().map(|seed| order(*seed)).collect();
        let mut all_keys = keys.clone();
        all_keys.sort();
        for (seed, expected) in seeds.iter().zip(&orders) {
            assert_eq!(
                &order(*seed),
                expected,
                "seed {seed} repeats its creator order"
            );
            let mut sorted = expected.clone();
            sorted.sort();
            assert_eq!(
                &sorted, &all_keys,
                "seed {seed} keeps every creator exactly once"
            );
        }
        let distinct: std::collections::HashSet<&Vec<String>> = orders.iter().collect();
        assert!(
            distinct.len() > 1,
            "different seeds reorder creators: {}",
            distinct.len()
        );
    }

    #[test]
    fn daily_seed_repeats_one_reader_day_and_varies_by_day_or_reader() {
        let day = daily_seed(7, "2026-12-20");
        assert_eq!(day, daily_seed(7, "2026-12-20"), "same reader and day repeat");
        assert_ne!(
            day,
            daily_seed(7, "2026-12-21"),
            "the next reader day reorders"
        );
        assert_ne!(
            day,
            daily_seed(8, "2026-12-20"),
            "another reader reorders"
        );
    }

    #[test]
    fn issue_tie_order_is_stable_per_seed_and_varies_across_seeds() {
        let ids: Vec<i64> = (1..=20).collect();
        let order = |seed: u32| {
            let mut sorted = ids.clone();
            sorted.sort_by_cached_key(|id| (issue_tie_key(seed, *id), *id));
            sorted
        };
        let seeds: Vec<u32> = (0..16).collect();
        let orders: Vec<Vec<i64>> = seeds.iter().map(|seed| order(*seed)).collect();
        for (seed, expected) in seeds.iter().zip(&orders) {
            assert_eq!(&order(*seed), expected, "seed {seed} repeats its tie order");
            let mut sorted = expected.clone();
            sorted.sort_unstable();
            assert_eq!(
                &sorted, &ids,
                "seed {seed} keeps every tied issue exactly once"
            );
        }
        let distinct: std::collections::HashSet<&Vec<i64>> = orders.iter().collect();
        assert!(
            distinct.len() > 1,
            "different seeds reorder equal-rated issues: {}",
            distinct.len()
        );
    }
}
