//! Bytes PostgreSQL sends to this process, counted per HTTP request (#7614).
//!
//! The pool's TLS connector wraps each socket before the TLS handshake and
//! counts the bytes read from it. These are encrypted wire bytes, the closest
//! number this process has to Neon's "data transfer out". A connection that
//! does not use TLS (a plain local test server) bypasses that connector, so
//! the test-only [`CountingRawConnector`] counts the raw socket instead
//! (#8358); without it a plain test database would report a misleading zero.
//!
//! A checkout credits its connection to the request that holds it. The bytes a
//! request reports are the bytes its connections read between checkout and the
//! end of the request. Never retain or emit SQL, parameters, or values here.

use deadpool_postgres::Object;
use std::{
    cell::RefCell,
    collections::HashMap,
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::task::JoinHandle;
use tokio_postgres::{Client as PgClient, Config as PgConfig, Error as PgError};
use tokio_postgres::tls::{MakeTlsConnect, TlsConnect};

pub mod summary;

/// Bytes read from one physical connection since it opened.
#[derive(Debug, Default)]
pub struct Counter(AtomicU64);

impl Counter {
    pub fn read(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn add(&self, bytes: u64) {
        self.0.fetch_add(bytes, Ordering::Relaxed);
    }
}

tokio::task_local! {
    /// Set around one pool checkout: a connection opened by it leaves its
    /// counter here, because the pool sets the connection key only afterwards.
    static OPENED: RefCell<Option<Arc<Counter>>>;
    /// Connections the current request checked out, with their count then.
    static HELD: RefCell<Vec<(Arc<Counter>, u64)>>;
}

/// Connections are keyed by their creation instant, as in `request_cancel`.
type ConnectionKey = Instant;

fn registry() -> std::sync::MutexGuard<'static, HashMap<ConnectionKey, Weak<Counter>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<ConnectionKey, Weak<Counter>>>> = OnceLock::new();
    REGISTRY
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Run one request and return the database bytes its connections read.
pub async fn measure<T>(request: impl Future<Output = T>) -> (T, u64) {
    HELD.scope(RefCell::default(), async {
        let result = request.await;
        let bytes = HELD.with(|held| held_bytes(&held.borrow()));
        (result, bytes)
    })
    .await
}

fn held_bytes(held: &[(Arc<Counter>, u64)]) -> u64 {
    held.iter()
        .map(|(counter, start)| counter.read().saturating_sub(*start))
        .fold(0, u64::saturating_add)
}

/// Run one pool checkout and credit the connection it returns to the request.
pub(crate) async fn checkout<E>(
    get: impl Future<Output = Result<Object, E>>,
) -> Result<Object, E> {
    let (result, opened) = OPENED
        .scope(RefCell::default(), async {
            let result = get.await;
            (result, OPENED.with(|slot| slot.borrow_mut().take()))
        })
        .await;
    if let Ok(connection) = &result {
        credit(Object::metrics(connection).created, opened);
    }
    result
}

/// Record a new connection's counter under its key, then credit the counter
/// to the current request. Outside a request nothing is credited.
fn credit(key: ConnectionKey, opened: Option<Arc<Counter>>) {
    let counter = {
        let mut registry = registry();
        if let Some(counter) = &opened {
            registry.retain(|_, counter| counter.strong_count() > 0);
            registry.insert(key, Arc::downgrade(counter));
        }
        registry.get(&key).and_then(Weak::upgrade)
    };
    let Some(counter) = counter else { return };
    let _ = HELD.try_with(|held| {
        let mut held = held.borrow_mut();
        // A connection checked out twice in one request counts once, from its
        // first checkout.
        if !held.iter().any(|(known, _)| Arc::ptr_eq(known, &counter)) {
            let start = counter.read();
            held.push((counter, start));
        }
    });
}

/// TLS connector wrapper that counts the bytes each new connection reads.
#[derive(Clone, Debug)]
pub struct Counting<T>(pub T);

impl<S, T> MakeTlsConnect<S> for Counting<T>
where
    T: MakeTlsConnect<CountedStream<S>>,
{
    type Stream = T::Stream;
    type TlsConnect = CountingConnect<T::TlsConnect>;
    type Error = T::Error;

    fn make_tls_connect(&mut self, domain: &str) -> Result<Self::TlsConnect, Self::Error> {
        self.0.make_tls_connect(domain).map(CountingConnect)
    }
}

/// One TLS handshake whose socket reports its bytes to a fresh counter.
pub struct CountingConnect<C>(C);

impl<S, C> TlsConnect<S> for CountingConnect<C>
where
    C: TlsConnect<CountedStream<S>>,
{
    type Stream = C::Stream;
    type Error = C::Error;
    type Future = C::Future;

    fn connect(self, stream: S) -> Self::Future {
        let counter = Arc::new(Counter::default());
        let _ = OPENED.try_with(|slot| *slot.borrow_mut() = Some(counter.clone()));
        self.0.connect(CountedStream { inner: stream, counter })
    }
}

/// A socket that adds every byte it reads to its connection's counter.
#[derive(Debug)]
pub struct CountedStream<S> {
    inner: S,
    counter: Arc<Counter>,
}

impl<S: AsyncRead + Unpin> AsyncRead for CountedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let poll = Pin::new(&mut self.inner).poll_read(context, buf);
        let read = buf.filled().len().saturating_sub(before);
        self.counter.add(read as u64);
        poll
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for CountedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(context, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write_vectored(context, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

/// One counted-raw connection attempt. `PreConnect` means no socket was
/// opened (or the TLS connector could not be built), so the caller delegates
/// to tokio-postgres' own connector and returns its real result or error
/// instead of fabricating one (the driver exposes no error constructor).
enum RawAttempt {
    Connected((PgClient, JoinHandle<()>)),
    PreConnect,
}

/// Connect over an already-counted socket: plain connections read through
/// the outer counter, TLS connections through the handshake counter that
/// [`CountingConnect`] leaves in `OPENED` (the uncredited outer counter
/// then also sees the encrypted bytes, but is never credited, so the
/// reported total counts each wire byte once).
async fn connect_counted_over<S>(
    socket: S,
    config: &PgConfig,
    mut tls: postgres_native_tls::MakeTlsConnector,
    domain: &str,
) -> Result<RawAttempt, PgError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let counter = Arc::new(Counter::default());
    let _ = OPENED.try_with(|slot| *slot.borrow_mut() = Some(counter.clone()));
    let counted = CountedStream {
        inner: socket,
        counter,
    };
    let connect = <postgres_native_tls::MakeTlsConnector as MakeTlsConnect<
        CountedStream<CountedStream<S>>,
    >>::make_tls_connect(&mut tls, domain);
    let Ok(connect) = connect else {
        return Ok(RawAttempt::PreConnect);
    };
    let (client, connection) = config
        .connect_raw(counted, CountingConnect(connect))
        .await?;
    let task = tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok(RawAttempt::Connected((client, task)))
}

/// tokio-postgres' own connector (the production [`Counting`] TLS pairing),
/// used whenever the counted-raw path cannot honestly run.
async fn delegate_connect(
    config: &PgConfig,
    tls: postgres_native_tls::MakeTlsConnector,
) -> Result<(PgClient, JoinHandle<()>), PgError> {
    let (client, connection) = config.connect(Counting(tls)).await?;
    let task = tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok((client, task))
}

async fn tcp_connect(
    addr: SocketAddr,
    timeout: Option<&Duration>,
) -> io::Result<tokio::net::TcpStream> {
    let connect = tokio::net::TcpStream::connect(addr);
    match timeout {
        Some(timeout) => match tokio::time::timeout(*timeout, connect).await {
            Ok(result) => result,
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "connection timed out",
            )),
        },
        None => connect.await,
    }
}

#[cfg(unix)]
async fn unix_connect(
    path: std::path::PathBuf,
    timeout: Option<&Duration>,
) -> io::Result<tokio::net::UnixStream> {
    let connect = tokio::net::UnixStream::connect(path);
    match timeout {
        Some(timeout) => match tokio::time::timeout(*timeout, connect).await {
            Ok(result) => result,
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "connection timed out",
            )),
        },
        None => connect.await,
    }
}

/// Open each configured host in order over a counted socket and connect
/// with `connect_raw`. Socket-open failures move to the next host; a
/// failure after the socket exists is the real PostgreSQL/TLS error.
async fn connect_counted(
    config: &PgConfig,
    tls: postgres_native_tls::MakeTlsConnector,
) -> Result<RawAttempt, PgError> {
    use tokio_postgres::config::Host;
    enum Addr {
        Tcp(String),
        #[cfg(unix)]
        Unix(std::path::PathBuf),
    }
    let hosts = config.get_hosts();
    let hostaddrs = config.get_hostaddrs();
    let num_hosts = hosts.len().max(hostaddrs.len());
    if num_hosts == 0 {
        return Ok(RawAttempt::PreConnect);
    }
    for index in 0..num_hosts {
        let port = config
            .get_ports()
            .get(index)
            .or_else(|| config.get_ports().first())
            .copied()
            .unwrap_or(5432);
        let hostname = match hosts.get(index) {
            Some(Host::Tcp(host)) => host.clone(),
            _ => String::new(),
        };
        let addr = if let Some(ip) = hostaddrs.get(index) {
            Addr::Tcp(ip.to_string())
        } else {
            match hosts.get(index) {
                Some(Host::Tcp(host)) => Addr::Tcp(host.clone()),
                #[cfg(unix)]
                Some(Host::Unix(path)) => Addr::Unix(path.clone()),
                None => continue,
            }
        };
        match addr {
            Addr::Tcp(host) => {
                let Ok(addrs) = tokio::net::lookup_host((host.as_str(), port)).await else {
                    continue;
                };
                for resolved in addrs {
                    let socket =
                        match tcp_connect(resolved, config.get_connect_timeout()).await {
                            Ok(socket) => socket,
                            Err(_) => continue,
                        };
                    let _ = socket.set_nodelay(true);
                    return connect_counted_over(socket, config, tls.clone(), &hostname).await;
                }
            }
            #[cfg(unix)]
            Addr::Unix(dir) => {
                let path = dir.join(format!(".s.PGSQL.{port}"));
                let Ok(socket) = unix_connect(path, config.get_connect_timeout()).await else {
                    continue;
                };
                return connect_counted_over(socket, config, tls.clone(), &hostname).await;
            }
        }
    }
    Ok(RawAttempt::PreConnect)
}

/// deadpool connector that counts bytes on plain (non-TLS) connections too
/// (#8358). The production pool keeps [`Counting`] over TLS, where every
/// Neon connection is encrypted; a disposable local test database is
/// usually plain, and tokio-postgres hands plain sockets to the connector
/// without ever calling `TlsConnect::connect`, so [`Counting`] alone logs
/// zero there — and zero is not a measurement. This connector opens the
/// socket itself, wraps it in [`CountedStream`], and drives
/// `Config::connect_raw`, so the same per-request counter works on either
/// transport. It is test support only: it does not set TCP keepalive or
/// user-timeout socket options, does not shuffle load-balanced hosts, and
/// delegates session-attribute checks (and any pre-connect failure) to the
/// driver's own connector.
#[derive(Clone)]
pub struct CountingRawConnector {
    tls: postgres_native_tls::MakeTlsConnector,
}

impl CountingRawConnector {
    pub fn new(tls: postgres_native_tls::MakeTlsConnector) -> Self {
        Self { tls }
    }
}

impl deadpool_postgres::Connect for CountingRawConnector {
    fn connect(
        &self,
        pg_config: &PgConfig,
    ) -> Pin<Box<dyn Future<Output = Result<(PgClient, JoinHandle<()>), PgError>> + Send + '_>>
    {
        let tls = self.tls.clone();
        let pg_config = pg_config.clone();
        Box::pin(async move {
            if pg_config.get_target_session_attrs()
                != tokio_postgres::config::TargetSessionAttrs::Any
            {
                return delegate_connect(&pg_config, tls).await;
            }
            match connect_counted(&pg_config, tls.clone()).await {
                Ok(RawAttempt::Connected(pair)) => Ok(pair),
                Ok(RawAttempt::PreConnect) => delegate_connect(&pg_config, tls).await,
                Err(error) => Err(error),
            }
        })
    }
}

#[cfg(test)]
mod tests;
