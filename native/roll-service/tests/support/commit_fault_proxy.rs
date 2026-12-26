//! PostgreSQL proxy that breaks a connection exactly around `COMMIT` (#7944).
//!
//! A fault fires on the protocol bytes of the next commit, never on a timer,
//! so "failed before commit" and "answer lost after commit" are exact. The
//! proxy also counts every byte PostgreSQL sends back.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        tcp::{OwnedReadHalf, OwnedWriteHalf},
        TcpListener, TcpStream,
    },
};

/// `COMMIT` as the client sends it and as the server's completion tag.
const COMMIT: &[u8] = b"COMMIT\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The next `COMMIT` never reaches PostgreSQL.
    BeforeCommit,
    /// PostgreSQL commits, and its answer never reaches the service.
    AfterCommit,
}

#[derive(Default)]
struct Shared {
    armed: Mutex<Option<Fault>>,
    received: AtomicU64,
}

pub struct CommitFaultProxy {
    url: String,
    shared: Arc<Shared>,
}

impl CommitFaultProxy {
    /// Listen on a free local port in front of the database in `url`.
    pub async fn start(url: &str) -> Self {
        let mut target = url::Url::parse(url).unwrap();
        let upstream = format!(
            "{}:{}",
            target.host_str().unwrap(),
            target.port().unwrap_or(5432)
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        target.set_host(Some("127.0.0.1")).unwrap();
        target
            .set_port(Some(listener.local_addr().unwrap().port()))
            .unwrap();
        let shared = Arc::new(Shared::default());
        let accepted = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let server = TcpStream::connect(&upstream).await.unwrap();
                // Without this, delayed ACKs add 40 ms to every statement.
                client.set_nodelay(true).unwrap();
                server.set_nodelay(true).unwrap();
                let (from_client, to_client) = client.into_split();
                let (from_server, to_server) = server.into_split();
                let shared = Arc::clone(&accepted);
                tokio::spawn(async move {
                    // Either side ending closes both sockets.
                    tokio::select! {
                        () = pump(from_client, to_server, &shared, Fault::BeforeCommit) => {}
                        () = pump(from_server, to_client, &shared, Fault::AfterCommit) => {}
                    }
                });
            }
        });
        Self {
            url: target.to_string(),
            shared,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Break the next commit that passes through.
    pub fn arm(&self, fault: Fault) {
        *self.shared.armed.lock().unwrap() = Some(fault);
    }

    pub fn has_fired(&self) -> bool {
        self.shared.armed.lock().unwrap().is_none()
    }

    /// Bytes PostgreSQL has sent since the proxy started, framing included.
    pub fn bytes_from_database(&self) -> u64 {
        self.shared.received.load(Ordering::SeqCst)
    }
}

async fn pump(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, shared: &Shared, fault: Fault) {
    let mut buffer = vec![0_u8; 16 * 1024];
    let mut seen = Vec::new();
    while let Ok(read @ 1..) = from.read(&mut buffer).await {
        if fault == Fault::AfterCommit {
            shared.received.fetch_add(read as u64, Ordering::SeqCst);
        }
        // Keep the end of the last chunk: the marker may span two reads.
        seen.extend_from_slice(&buffer[..read]);
        let commit = seen.windows(COMMIT.len()).any(|bytes| bytes == COMMIT);
        seen.drain(..seen.len().saturating_sub(COMMIT.len() - 1));
        if commit {
            let mut armed = shared.armed.lock().unwrap();
            if *armed == Some(fault) {
                *armed = None;
                return;
            }
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            return;
        }
    }
}
