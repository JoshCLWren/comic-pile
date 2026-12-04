#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Emit the native bug-report same-path OpenAPI contract.
use comicpile_roll_service::bug_reports_create::BugReportsApi;
use utoipa::OpenApi;

fn main() {
    println!(
        "{}",
        BugReportsApi::openapi()
            .to_pretty_json()
            .expect("serializable OpenAPI document")
    );
}
