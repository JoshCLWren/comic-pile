//! Reusable database-transfer budget support for DB-backed HTTP tests
//! (#8358, ADR R8/R9).
//!
//! [`counting_app_state`] builds the canonical test state on a pool whose
//! connections count wire bytes on TLS *and* plain sockets (see
//! [`crate::db::transfer::CountingRawConnector`]), so the disposable
//! non-TLS test database measures the same per-request `db_bytes` the
//! production ingress logs. The budget helpers fail closed: a zero byte
//! count means "unmeasured", never "within budget".

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::{config::Config, db::transfer::CountingRawConnector, AppState};
use deadpool_postgres::{Hook, Manager, ManagerConfig, Pool, RecyclingMethod, Runtime, Timeouts};
use postgres_native_tls::MakeTlsConnector;
use std::{future::Future, sync::Arc};

/// ADR R8: one ordinary reader action reads at most this many database
/// wire bytes on the 1,000-series fixture.
pub const DB_WIRE_BYTE_BUDGET: u64 = 100_000;

/// Build a test [`AppState`] whose pool counts database wire bytes on
/// plain and TLS connections alike, with the recording fake outbound
/// client forced in (the same guard as `test_support::test_app_state`).
pub fn counting_app_state(config: Config) -> AppState {
    let tls = native_tls::TlsConnector::new().expect("test TLS initialization");
    crate::request_cancel::install_tls(MakeTlsConnector::new(tls.clone()));
    let database = config.database.clone();
    let manager = Manager::from_connect(
        database,
        CountingRawConnector::new(MakeTlsConnector::new(tls)),
        ManagerConfig {
            recycling_method: RecyclingMethod::Fast,
        },
    );
    let pool = Pool::builder(manager)
        .pre_recycle(Hook::sync_fn(crate::request_cancel::pre_recycle))
        .max_size(config.pool_size)
        .runtime(Runtime::Tokio1)
        .timeouts(Timeouts {
            wait: Some(config.pool_timeout),
            create: Some(config.pool_timeout),
            recycle: Some(config.pool_timeout),
        })
        .build()
        .expect("counting test pool");
    let state = AppState {
        pool,
        jwt_secret: config.jwt_secret,
        preview_token_secret: config.preview_token_secret,
        request_timeout: config.request_timeout,
        access_token_expire_minutes: config.access_token_expire_minutes,
        refresh_token_expire_days: config.refresh_token_expire_days,
        publication_policy: config.publication_policy,
        environment: config.environment,
        connection_recovery: true,
        outbound: Arc::new(crate::outbound::RecordingFakeOutbound::new()),
        comicvine_limits: crate::comicvine_limits::ComicVineLimits::default(),
    };
    assert!(
        state.outbound.is_fake(),
        "counting test app state must use the recording fake outbound client"
    );
    state
}

/// Whether a wire-byte measurement never ran (a plain connection through
/// the production TLS-only counter, or no checkout at all). Zero is not a
/// passing budget measurement.
pub fn wire_is_unmeasured(bytes: u64) -> bool {
    bytes == 0
}

/// Whether measured wire bytes exceed the R8 budget.
pub fn wire_exceeds_budget(bytes: u64) -> bool {
    bytes > DB_WIRE_BYTE_BUDGET
}

/// Assert one warm wire-byte measurement is real (non-zero) and within
/// the R8 budget. Cold connection/handshake bytes are credited at
/// checkout, so callers warm the pool first and report cold separately.
pub fn assert_wire_budget(scenario: &str, bytes: u64) {
    assert!(
        !wire_is_unmeasured(bytes),
        "{scenario}: 0 database wire bytes measured; an unmeasured result \
         cannot pass a budget test (non-TLS counting needs \
         counting_app_state)"
    );
    assert!(
        !wire_exceeds_budget(bytes),
        "{scenario}: {bytes} database wire bytes exceed the \
         {DB_WIRE_BYTE_BUDGET}-byte R8 budget"
    );
}

/// Run one future under the per-request wire-byte counter and return its
/// output with the bytes its checked-out connections read.
pub async fn measure_wire<T>(request: impl Future<Output = T>) -> (T, u64) {
    crate::db::transfer::measure(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_and_oversized_measurements_fail_the_budget_helper() {
        assert!(wire_is_unmeasured(0));
        assert!(!wire_is_unmeasured(1));
        assert!(wire_exceeds_budget(DB_WIRE_BYTE_BUDGET + 1));
        assert!(!wire_exceeds_budget(DB_WIRE_BYTE_BUDGET));
        assert!(std::panic::catch_unwind(|| assert_wire_budget("zero", 0)).is_err());
        assert!(
            std::panic::catch_unwind(|| assert_wire_budget("over", DB_WIRE_BYTE_BUDGET + 1))
                .is_err()
        );
        assert_wire_budget("within", DB_WIRE_BYTE_BUDGET);
    }

    #[tokio::test]
    async fn an_empty_measurement_is_unmeasured_not_free() {
        let ((), bytes) = measure_wire(async {}).await;
        assert!(wire_is_unmeasured(bytes));
    }
}
