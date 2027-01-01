use super::summary::{agent_class, route_key, Hour, RouteTotal};
use super::*;
use std::future::{ready, Ready};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_postgres::tls::{ChannelBinding, TlsStream};

/// Hands the socket through unchanged, so a test can drive both ends.
#[derive(Clone, Debug)]
struct Passthrough;

struct PassStream<S>(S);

impl<S: AsyncRead + Unpin> AsyncRead for PassStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(context, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PassStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(context, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(context)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> TlsStream for PassStream<S> {
    fn channel_binding(&self) -> ChannelBinding {
        ChannelBinding::none()
    }
}

impl<S> MakeTlsConnect<S> for Passthrough
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    type Stream = PassStream<S>;
    type TlsConnect = Passthrough;
    type Error = io::Error;

    fn make_tls_connect(&mut self, _domain: &str) -> Result<Self::TlsConnect, Self::Error> {
        Ok(Passthrough)
    }
}

impl<S> TlsConnect<S> for Passthrough
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    type Stream = PassStream<S>;
    type Error = io::Error;
    type Future = Ready<Result<PassStream<S>, io::Error>>;

    fn connect(self, stream: S) -> Self::Future {
        ready(Ok(PassStream(stream)))
    }
}

#[tokio::test]
async fn counted_stream_adds_every_byte_it_reads() {
    let (client, mut server) = tokio::io::duplex(64);
    let counter = Arc::new(Counter::default());
    let mut stream = CountedStream {
        inner: client,
        counter: counter.clone(),
    };
    server.write_all(b"0123456789").await.unwrap();
    stream.write_all(b"sent bytes are not counted").await.unwrap();
    let mut buf = [0_u8; 10];
    stream.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"0123456789");
    assert_eq!(counter.read(), 10);
}

#[tokio::test]
async fn a_new_connection_leaves_its_counter_for_the_checkout() {
    let (opened, received) = OPENED
        .scope(RefCell::default(), async {
            let (client, mut server) = tokio::io::duplex(64);
            let connect = MakeTlsConnect::<tokio::io::DuplexStream>::make_tls_connect(
                &mut Counting(Passthrough),
                "db.example",
            )
            .unwrap();
            let mut stream = connect.connect(client).await.unwrap();
            server.write_all(b"seven!!").await.unwrap();
            let mut buf = [0_u8; 7];
            stream.read_exact(&mut buf).await.unwrap();
            (OPENED.with(|slot| slot.borrow_mut().take()), buf)
        })
        .await;
    assert_eq!(&received, b"seven!!");
    assert_eq!(opened.expect("counter handed off").read(), 7);
}

#[tokio::test]
async fn a_request_counts_only_bytes_read_after_its_checkout() {
    let counter = Arc::new(Counter::default());
    counter.add(100);
    let ((), bytes) = measure(async {
        credit(Instant::now(), Some(counter.clone()));
        counter.add(300);
    })
    .await;
    assert_eq!(bytes, 300);
}

#[tokio::test]
async fn a_connection_checked_out_twice_counts_once() {
    let counter = Arc::new(Counter::default());
    let key = Instant::now();
    let ((), bytes) = measure(async {
        credit(key, Some(counter.clone()));
        counter.add(40);
        credit(key, None);
        counter.add(2);
    })
    .await;
    assert_eq!(bytes, 42);
}

#[tokio::test]
async fn a_recycled_connection_is_found_by_its_key() {
    let counter = Arc::new(Counter::default());
    let key = Instant::now();
    credit(key, Some(counter.clone()));
    let ((), bytes) = measure(async {
        credit(key, None);
        counter.add(9);
    })
    .await;
    assert_eq!(bytes, 9);
}

#[tokio::test]
async fn requests_do_not_count_each_others_connections() {
    let first = Arc::new(Counter::default());
    let second = Arc::new(Counter::default());
    let (((), a), ((), b)) = tokio::join!(
        measure(async {
            credit(Instant::now(), Some(first.clone()));
            first.add(5);
            tokio::task::yield_now().await;
        }),
        measure(async {
            credit(Instant::now(), Some(second.clone()));
            second.add(7);
            tokio::task::yield_now().await;
        }),
    );
    assert_eq!((a, b), (5, 7));
}

#[test]
fn a_checkout_outside_a_request_is_not_credited() {
    credit(Instant::now(), Some(Arc::new(Counter::default())));
}

#[test]
fn the_first_request_of_a_new_hour_returns_the_finished_hour() {
    let mut hour = Hour::default();
    assert!(hour.record(10, "/api/v2/roll", 500).is_none());
    assert!(hour.record(10, "/api/v2/roll", 250).is_none());
    assert!(hour.record(10, "/api/v2/threads", 100).is_none());
    let finished = hour.record(11, "/api/v2/roll", 1).expect("hour 10 ends");
    assert_eq!(finished.hour, 10);
    assert_eq!(finished.bytes(), 850);
    assert_eq!(
        finished.top(),
        vec![
            (
                "/api/v2/roll",
                RouteTotal {
                    bytes: 750,
                    requests: 2
                }
            ),
            (
                "/api/v2/threads",
                RouteTotal {
                    bytes: 100,
                    requests: 1
                }
            ),
        ]
    );
    assert_eq!(hour.bytes(), 1);
}

#[test]
fn routes_past_the_limit_share_one_entry() {
    let mut hour = Hour::default();
    for route in 0..250 {
        hour.record(1, &format!("/route-{route}"), 1);
    }
    assert_eq!(hour.routes.len(), 201);
    assert_eq!(hour.routes["(other routes)"].requests, 50);
}

#[test]
fn route_keys_hide_record_ids() {
    assert_eq!(
        route_key("/api/v2/issues/1139025/rating"),
        "/api/v2/issues/{id}/rating"
    );
    assert_eq!(
        route_key("/api/v2/lists/0b0c4b5e-6a3e-4b8c-9f55-2a1f8b6c9d10"),
        "/api/v2/lists/{id}"
    );
    assert_eq!(route_key("/api/v2/roll"), "/api/v2/roll");
}

#[test]
fn caller_classes_are_coarse() {
    assert_eq!(agent_class(None), "none");
    assert_eq!(
        agent_class(Some("Mozilla/5.0 (X11; Linux x86_64; rv:160.0) Firefox/160.0")),
        "browser"
    );
    assert_eq!(agent_class(Some("Mozilla/5.0 HeadlessChrome/120")), "automation");
    assert_eq!(agent_class(Some("curl/8.5.0")), "script");
    assert_eq!(agent_class(Some("vercel-healthcheck")), "other");
}

/// Real TLS against PostgreSQL. Set `RUST_ROLL_TEST_TLS_DATABASE_URL` to a
/// local server with `ssl = on`; the test accepts its self-signed certificate.
/// Returning early without that topology is not budget evidence (#8358):
/// plain-database wire bytes are enforced by `tests/db_transfer_budget_8358.rs`.
#[tokio::test]
async fn tls_reads_are_counted_and_repeat_exactly() {
    let Ok(url) = std::env::var("RUST_ROLL_TEST_TLS_DATABASE_URL") else {
        return;
    };
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap();
    let manager = deadpool_postgres::Manager::from_config(
        url.parse().expect("TLS test database URL"),
        Counting(postgres_native_tls::MakeTlsConnector::new(tls)),
        deadpool_postgres::ManagerConfig::default(),
    );
    let pool = deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .unwrap();
    let mut runs = Vec::new();
    for _ in 0..3 {
        let ((), bytes) = measure(async {
            let connection = checkout(pool.get()).await.expect("TLS connection");
            let row = connection
                .query_one("SELECT repeat('x', 5000)", &[])
                .await
                .unwrap();
            assert_eq!(row.get::<_, String>(0).len(), 5000);
        })
        .await;
        runs.push(bytes);
    }
    // The first exchange on a new connection differs by a few dozen bytes
    // (measured 5,130 then 5,163), so compare the warm runs.
    assert!(
        runs.iter().all(|bytes| (5000..5400).contains(bytes)),
        "the 5,000-byte result is counted, with little overhead: {runs:?}"
    );
    assert_eq!(runs[1], runs[2], "the same query reads the same bytes: {runs:?}");
}
