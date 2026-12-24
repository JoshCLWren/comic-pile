//! Deterministic, byte-transparent PostgreSQL fault proxy (#7944).
//!
//! It introduces controlled failures without sleeping against live production:
//! sever one exact statement before it reaches PostgreSQL, lose the COMMIT
//! response after PostgreSQL has committed, or hold new connections for a
//! bounded simulated cold wake. Every fault is one-shot and signals the test
//! when it fires, so retries are driven by observed faults rather than sleeps.

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Notify,
};

#[derive(Clone, Debug)]
pub(super) enum Fault {
    None,
    /// Drop the client chunk containing this SQL marker and close both sockets.
    SeverStatement(&'static str),
    /// Let COMMIT complete on the server, then drop its response and close.
    LoseCommitResponse,
    /// Hold up to `count` new connections for `delay` before dialing upstream.
    HoldConnections {
        delay: Duration,
        count: usize,
    },
}

#[derive(Clone, Default)]
struct Signal {
    count: Arc<AtomicUsize>,
    notify: Arc<Notify>,
}

impl Signal {
    fn fire(&self) {
        self.count.fetch_add(1, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    async fn wait_after(&self, before: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            if self.count() > before {
                return;
            }
            tokio::time::timeout_at(deadline, self.notify.notified())
                .await
                .expect("armed fault fired");
        }
    }
}

pub(super) struct FaultProxy {
    pub address: std::net::SocketAddr,
    fault: Arc<Mutex<Fault>>,
    triggered: Signal,
    holds_started: Signal,
}

impl FaultProxy {
    pub(super) async fn start(upstream: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fault proxy");
        let address = listener.local_addr().expect("fault proxy address");
        let fault = Arc::new(Mutex::new(Fault::None));
        let triggered = Signal::default();
        let holds_started = Signal::default();
        let (server_fault, server_triggered, server_holds) =
            (Arc::clone(&fault), triggered.clone(), holds_started.clone());
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let upstream = upstream.clone();
                let (fault, triggered, holds_started) = (
                    Arc::clone(&server_fault),
                    server_triggered.clone(),
                    server_holds.clone(),
                );
                tokio::spawn(async move {
                    forward(client, &upstream, fault, triggered, holds_started).await;
                });
            }
        });
        Self {
            address,
            fault,
            triggered,
            holds_started,
        }
    }

    pub(super) fn arm(&self, fault: Fault) {
        *self.fault.lock().expect("fault lock") = fault;
    }

    pub(super) fn triggered_count(&self) -> usize {
        self.triggered.count()
    }

    pub(super) async fn wait_triggered_after(&self, before: usize) {
        self.triggered.wait_after(before).await;
    }

    pub(super) fn holds_started_count(&self) -> usize {
        self.holds_started.count()
    }

    pub(super) async fn wait_hold_started_after(&self, before: usize) {
        self.holds_started.wait_after(before).await;
    }
}

fn take_fault(fault: &Arc<Mutex<Fault>>) -> Fault {
    let mut guard = fault.lock().expect("fault lock");
    std::mem::replace(&mut *guard, Fault::None)
}

/// Peek a fault without consuming it (used for the multi-connection hold).
fn peek_fault(fault: &Arc<Mutex<Fault>>) -> Fault {
    fault.lock().expect("fault lock").clone()
}

async fn forward(
    client: TcpStream,
    upstream: &str,
    fault: Arc<Mutex<Fault>>,
    triggered: Signal,
    holds_started: Signal,
) {
    if let Fault::HoldConnections { delay, .. } = peek_fault(&fault) {
        {
            let mut guard = fault.lock().expect("fault lock");
            if let Fault::HoldConnections { count: left, .. } = *guard {
                *guard = if left <= 1 {
                    Fault::None
                } else {
                    Fault::HoldConnections {
                        delay,
                        count: left - 1,
                    }
                };
            }
        }
        holds_started.fire();
        tokio::time::sleep(delay).await;
    }
    let Ok(server) = TcpStream::connect(upstream).await else {
        return;
    };
    let (mut client_read, mut client_write) = client.into_split();
    let (mut server_read, mut server_write) = server.into_split();
    let c2s_fault = Arc::clone(&fault);
    let c2s_triggered = triggered.clone();
    let client_to_server = async {
        let mut buffer = [0u8; 16 * 1024];
        let mut tail = Vec::new();
        loop {
            let read = match client_read.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(read) => read,
            };
            tail.extend_from_slice(&buffer[..read]);
            if tail.len() > 64 * 1024 {
                let keep = tail.len() - 64 * 1024;
                tail.drain(..keep);
            }
            if let Fault::SeverStatement(marker) = take_fault(&c2s_fault) {
                if tail.windows(marker.len()).any(|w| w == marker.as_bytes()) {
                    c2s_triggered.fire();
                    return;
                }
                // Fault belonged to another connection's statement: restore it.
                *c2s_fault.lock().expect("fault lock") = Fault::SeverStatement(marker);
            }
            if server_write.write_all(&buffer[..read]).await.is_err() {
                return;
            }
        }
    };
    let s2c_fault = Arc::clone(&fault);
    let s2c_triggered = triggered;
    let server_to_client = async {
        let mut buffer = [0u8; 16 * 1024];
        let mut tail = Vec::new();
        loop {
            let read = match server_read.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(read) => read,
            };
            tail.extend_from_slice(&buffer[..read]);
            if tail.len() > 64 * 1024 {
                let keep = tail.len() - 64 * 1024;
                tail.drain(..keep);
            }
            if matches!(peek_fault(&s2c_fault), Fault::LoseCommitResponse)
                && tail.windows(b"COMMIT\0".len()).any(|w| w == b"COMMIT\0")
            {
                take_fault(&s2c_fault);
                s2c_triggered.fire();
                return;
            }
            if client_write.write_all(&buffer[..read]).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        _ = client_to_server => {}
        _ = server_to_client => {}
    }
}
