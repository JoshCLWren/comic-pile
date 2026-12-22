//! Database connection setup for the offline CBL ingest client.
use crate::cbl_ingest::IngestError;
use native_tls::TlsConnector;
use postgres_native_tls::MakeTlsConnector;
use tokio_postgres::{Client, Config as PostgresConfig};

/// Fixed PostgreSQL client name so `pg_stat_activity` can identify this ingest client (#7683).
pub const CBL_INGEST_APPLICATION_NAME: &str = "comicpile-cbl-ingest";

/// Parse a database URL into a config that names this ingest client.
pub fn connection_config(database_url: &str) -> Result<PostgresConfig, IngestError> {
    let raw = database_url.trim();
    let url = [
        "postgresql+asyncpg://",
        "postgresql+psycopg://",
        "postgresql+psycopg2://",
    ]
    .iter()
    .find_map(|prefix| raw.strip_prefix(prefix))
    .map_or_else(|| raw.to_string(), |rest| format!("postgresql://{rest}"));
    let mut config: PostgresConfig = url
        .parse()
        .map_err(|error| IngestError::new(format!("invalid database URL: {error}")))?;
    config.application_name(CBL_INGEST_APPLICATION_NAME);
    Ok(config)
}

/// Connect with the same credential source as the trusted migration runner.
pub async fn connect(database_url: &str) -> Result<Client, IngestError> {
    let config = connection_config(database_url)?;
    let tls = TlsConnector::new()
        .map_err(|error| IngestError::new(format!("TLS initialization failed: {error}")))?;
    let (client, connection) = config
        .connect(MakeTlsConnector::new(tls))
        .await
        .map_err(|_error| IngestError::new("database connection failed"))?;
    tokio::spawn(connection);
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_config_names_the_ingest_client() {
        let config = connection_config(
            "postgresql+asyncpg://reader:secret@db.example/app?application_name=other",
        )
        .expect("a valid database URL must parse");
        assert_eq!(
            config.get_application_name(),
            Some(CBL_INGEST_APPLICATION_NAME)
        );
    }
}
