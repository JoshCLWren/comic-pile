//! Before deploying the paired authority/strict-frontier change, run:
//! cargo run --locked -p comicpile-roll-service --example personal_mode_preflight
//! Requires a read-only DATABASE_URL. No HTTP route, credentials or titles in output.
use comicpile_roll_service::{cbl_ingest::connect, global_cbl::cutover::preflight};
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL is required");
        return ExitCode::FAILURE;
    };
    let Ok(mut client) = connect(&url).await else {
        eprintln!("Unable to connect for the read-only mode audit");
        return ExitCode::FAILURE;
    };
    let Ok(checks) = preflight(&mut client).await else {
        eprintln!("Mode audit failed; do not deploy");
        return ExitCode::FAILURE;
    };
    let Ok(report) = serde_json::to_string(&checks) else {
        return ExitCode::FAILURE;
    };
    println!("{report}");
    if checks.iter().all(|check| check.valid) {
        ExitCode::SUCCESS
    } else {
        eprintln!("Invalid personal reading graph; do not deploy");
        ExitCode::FAILURE
    }
}
