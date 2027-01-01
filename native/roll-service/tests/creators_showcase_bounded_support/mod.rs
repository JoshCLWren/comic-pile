#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Counting-pool harness for `creators_showcase_bounded_http` (#8355): a
//! deadpool connector that counts raw socket bytes on the plain disposable
//! test database, where the production TLS-only counter would log zero.

use comicpile_roll_service::{config::Config, test_support, AppState};
use deadpool_postgres::{
    Connect, Manager, ManagerConfig, Pool, RecyclingMethod, Runtime, Timeouts,
};
use std::{
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    task::JoinHandle,
};
use tokio_postgres::{Client as PgClient, Config as PgConfig, Error as PgError};

/// A socket wrapper that adds every byte read to one connection's counter.
struct CountedStream<S> {
    inner: S,
    counter: Arc<AtomicU64>,
}

impl<S: AsyncRead + Unpin> AsyncRead for CountedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let poll = Pin::new(&mut self.inner).poll_read(cx, buf);
        let read = buf.filled().len().saturating_sub(before);
        self.counter.fetch_add(read as u64, Ordering::Relaxed);
        poll
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for CountedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize, io::Error>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), io::Error>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), io::Error>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<Result<usize, io::Error>> {
        Pin::new(&mut self.inner).poll_write_vectored(cx, bufs)
    }
}

/// Registry of every connection counter this suite's pool has opened.
#[derive(Clone)]
pub(super) struct WireMeter {
    counters: Arc<Mutex<Vec<Arc<AtomicU64>>>>,
}

impl WireMeter {
    fn total(&self) -> u64 {
        self.counters
            .lock()
            .unwrap()
            .iter()
            .map(|counter| counter.load(Ordering::Relaxed))
            .fold(0, u64::saturating_add)
    }

    /// Run one request and return the wire bytes its connections read in
    /// that window (auth, day clock and handler reads included).
    pub(super) async fn measure<T>(&self, request: impl Future<Output = T>) -> (T, u64) {
        let before = self.total();
        let output = request.await;
        (output, self.total().saturating_sub(before))
    }
}

/// deadpool connector counting raw socket bytes on the plain test database.
/// Opens each configured host itself and drives `connect_raw` over the
/// counted socket; pre-connect failures delegate to the driver's own plain
/// connector. (The production pool keeps its TLS counting connector; this
/// suite's database is the disposable non-TLS CI topology.)
#[derive(Clone)]
struct CountingConnector {
    meter: WireMeter,
}

async fn connect_over<S>(
    socket: S,
    pg_config: &PgConfig,
    meter: &WireMeter,
) -> Result<(PgClient, JoinHandle<()>), PgError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let counter = Arc::new(AtomicU64::new(0));
    meter.counters.lock().unwrap().push(counter.clone());
    let counted = CountedStream {
        inner: socket,
        counter,
    };
    let (client, connection) = pg_config
        .connect_raw(counted, tokio_postgres::NoTls)
        .await?;
    let task = tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok((client, task))
}

async fn tcp_connect(
    addr: SocketAddr,
    timeout: Option<Duration>,
) -> Result<tokio::net::TcpStream, io::Error> {
    let connect = tokio::net::TcpStream::connect(addr);
    match timeout {
        Some(timeout) => match tokio::time::timeout(timeout, connect).await {
            Ok(result) => result,
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "connection timed out",
            )),
        },
        None => connect.await,
    }
}

async fn connect_counted(
    pg_config: &PgConfig,
    meter: &WireMeter,
) -> Result<(PgClient, JoinHandle<()>), PgError> {
    use tokio_postgres::config::Host;
    let hosts = pg_config.get_hosts();
    let hostaddrs = pg_config.get_hostaddrs();
    let ports = pg_config.get_ports();
    let timeout = pg_config.get_connect_timeout().copied();
    let count = hosts.len().max(hostaddrs.len());
    for index in 0..count {
        let port = ports
            .get(index)
            .or_else(|| ports.first())
            .copied()
            .unwrap_or(5432);
        let tcp_host = match hostaddrs.get(index) {
            Some(ip) => Some(ip.to_string()),
            None => match hosts.get(index) {
                Some(Host::Tcp(host)) => Some(host.clone()),
                _ => None,
            },
        };
        if let Some(host) = tcp_host {
            let Ok(addrs) = tokio::net::lookup_host((host.as_str(), port)).await else {
                continue;
            };
            for addr in addrs {
                let Ok(socket) = tcp_connect(addr, timeout).await else {
                    continue;
                };
                let _ = socket.set_nodelay(true);
                return connect_over(socket, pg_config, meter).await;
            }
            continue;
        }
        #[cfg(unix)]
        if let Some(Host::Unix(dir)) = hosts.get(index) {
            let path = dir.join(format!(".s.PGSQL.{port}"));
            let connect = tokio::net::UnixStream::connect(path);
            let result = match timeout {
                Some(timeout) => tokio::time::timeout(timeout, connect).await,
                None => Ok(connect.await),
            };
            if let Ok(Ok(socket)) = result {
                return connect_over(socket, pg_config, meter).await;
            }
        }
    }
    let (client, connection) = pg_config.connect(tokio_postgres::NoTls).await?;
    let task = tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok((client, task))
}

impl Connect for CountingConnector {
    fn connect(
        &self,
        pg_config: &PgConfig,
    ) -> Pin<Box<dyn Future<Output = Result<(PgClient, JoinHandle<()>), PgError>> + Send + '_>>
    {
        let meter = self.meter.clone();
        let pg_config = pg_config.clone();
        Box::pin(async move { connect_counted(&pg_config, &meter).await })
    }
}

/// The canonical test state on this suite's counting pool.
pub(super) async fn counting_state() -> (Arc<AppState>, WireMeter) {
    let url = test_support::database_url().await;
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".into()),
        "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
        _ => None,
    })
    .unwrap();
    let database = config.database.clone();
    let pool_size = config.pool_size;
    let pool_timeout = config.pool_timeout;
    let meter = WireMeter {
        counters: Arc::new(Mutex::new(Vec::new())),
    };
    let manager = Manager::from_connect(
        database,
        CountingConnector {
            meter: meter.clone(),
        },
        ManagerConfig {
            recycling_method: RecyclingMethod::Fast,
        },
    );
    let pool = Pool::builder(manager)
        .max_size(pool_size)
        .runtime(Runtime::Tokio1)
        .timeouts(Timeouts {
            wait: Some(pool_timeout),
            create: Some(pool_timeout),
            recycle: Some(pool_timeout),
        })
        .build()
        .unwrap();
    let mut state = test_support::test_app_state(config);
    state.pool = pool;
    (Arc::new(state), meter)
}

