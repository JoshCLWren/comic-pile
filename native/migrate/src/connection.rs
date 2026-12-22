//! Database connection setup for the `comicpile-migrate` binary.
use crate::MigrateError;

/// Fixed PostgreSQL client name so `pg_stat_activity` can identify this runner (#7683).
pub const APPLICATION_NAME: &str = "comicpile-migrate";

/// Build a connection config for a database URL, always naming this client.
pub fn connection_config(url: &str) -> Result<tokio_postgres::Config, MigrateError> {
    let mut config: tokio_postgres::Config = url
        .parse()
        .map_err(|e| MigrateError(format!("invalid database URL: {e}")))?;
    config.application_name(APPLICATION_NAME);
    Ok(config)
}

/// Connect, using TLS when the URL's `sslmode` asks for it.
pub async fn connect(url: &str) -> Result<tokio_postgres::Client, MigrateError> {
    let config = connection_config(url)?;
    let tls = native_tls::TlsConnector::new()
        .map_err(|e| MigrateError(format!("TLS initialisation failed: {e}")))?;
    let (client, connection) = config
        .connect(postgres_native_tls::MakeTlsConnector::new(tls))
        .await?;
    tokio::spawn(connection);
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_config_names_the_migrate_client() {
        let result = connection_config(
            "postgresql://runner:secret@db.example/app?sslmode=require&application_name=other",
        );
        let Ok(config) = result else {
            panic!("a valid database URL must parse");
        };
        assert_eq!(config.get_application_name(), Some("comicpile-migrate"));
    }
}
