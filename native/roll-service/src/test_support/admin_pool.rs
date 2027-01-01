//! Test-only admin pool used to provision the test role and run test DDL.

use crate::AppState;

use super::{admin_url, state_from_url};

static ADMIN_STATE: tokio::sync::OnceCell<std::sync::Arc<AppState>> =
    tokio::sync::OnceCell::const_new();

/// Connections the admin pool needs: one is enough because every admin
/// operation runs exactly once per process, guarded by the schema and
/// provisioned cells, rather than once per test.
const ADMIN_POOL_SIZE: usize = 1;

/// Admin pool: provisions the test role and runs test DDL in tests.
pub(crate) async fn admin_state() -> Option<std::sync::Arc<AppState>> {
    let url = admin_url()?;
    let state = ADMIN_STATE
        .get_or_init(
            || async move { std::sync::Arc::new(state_from_url(&url, ADMIN_POOL_SIZE, false)) },
        )
        .await;
    Some(state.clone())
}
