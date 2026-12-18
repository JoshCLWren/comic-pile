#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Emit the native same-path issue read-state contract for the retained browser URLs.
fn main() {
    println!(
        "{}",
        crate::issue_read_state::contract_routes()
            .into_openapi()
            .to_pretty_json()
            .expect("serializable native same-path issue read-state contract")
    );
}
