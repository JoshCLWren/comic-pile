//! Shared test-only fixtures for the series-mapping preview tests: a fixed
//! Comic Vine volume id/API key and a guard that swaps `COMICVINE_API_KEY`
//! for the provider's canned test responses, restored on drop. Split out of
//! `catalog_series_mapping_preview.rs` to keep both files under the line cap.

pub(super) const QUEUE_MAPPING_USER_ID: i32 = 9001;
pub(super) const QUEUE_MAPPING_VOLUME_ID: &str = "5610777";
pub(super) const QUEUE_MAPPING_API_KEY: &str = "TESTKEY123";

pub(super) struct ComicVineKeyEnv {
    previous: Option<String>,
}

impl ComicVineKeyEnv {
    pub(super) fn install() -> Self {
        let previous = std::env::var("COMICVINE_API_KEY").ok();
        std::env::set_var("COMICVINE_API_KEY", QUEUE_MAPPING_API_KEY);
        Self { previous }
    }
}

impl Drop for ComicVineKeyEnv {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
            None => std::env::remove_var("COMICVINE_API_KEY"),
        }
    }
}
