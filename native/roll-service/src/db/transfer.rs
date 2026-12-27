//! Bytes PostgreSQL sends to this process, counted per HTTP request (#7614).
//!
//! The pool's TLS connector wraps each socket before the TLS handshake and
//! counts the bytes read from it. These are encrypted wire bytes, the closest
//! number this process has to Neon's "data transfer out". A connection that
//! does not use TLS (a plain local test server) is not counted.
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
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    task::{Context, Poll},
    time::Instant,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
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

#[cfg(test)]
mod tests;
