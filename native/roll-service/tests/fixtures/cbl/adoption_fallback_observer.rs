//! Observe driver commands and raw fallback rows during the mounted test only.

use std::cell::RefCell;
use tracing::{
    field::{Field, Visit},
    Event, Subscriber,
};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

thread_local! {
    static FALLBACK_ROWS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static SQL_CAPTURE: RefCell<Option<SqlCapture>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub(super) struct SqlCapture {
    pub(super) commands: usize,
    pub(super) in_transaction: bool,
    pub(super) committed: bool,
    pub(super) whole_volume_preloads: usize,
    pub(super) paired_fallback_queries: usize,
}

struct FallbackRowRecorder;

impl log::Log for FallbackRowRecorder {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        SQL_CAPTURE.with_borrow(Option::is_some)
            && matches!(
                metadata.target(),
                "tokio_postgres::prepare"
                    | "tokio_postgres::query"
                    | "tokio_postgres::simple_query"
            )
    }

    fn log(&self, record: &log::Record<'_>) {
        SQL_CAPTURE.with_borrow_mut(|capture| {
            let Some(capture) = capture else { return };
            match record.target() {
                "tokio_postgres::prepare" => {
                    let event = record.args().to_string();
                    let sql = event.split_whitespace().collect::<Vec<_>>().join(" ");
                    if sql.contains("SELECT id FROM issues WHERE thread_id = ANY(") {
                        capture.whole_volume_preloads += 1;
                    }
                    if sql.contains("SELECT i.id, i.status::text")
                        && sql.contains("FROM unnest(")
                        && (sql.contains("AS keys(title, number)")
                            || sql.contains("AS keys(volume, number)"))
                    {
                        capture.paired_fallback_queries += 1;
                    }
                }
                "tokio_postgres::query" if capture.in_transaction => {
                    capture.commands += 1;
                }
                "tokio_postgres::simple_query" => match record.args().to_string().as_str() {
                    "executing statement batch: START TRANSACTION" => {
                        assert!(!capture.in_transaction && !capture.committed);
                        capture.in_transaction = true;
                        capture.commands += 1;
                    }
                    "executing statement batch: COMMIT" => {
                        assert!(capture.in_transaction);
                        capture.in_transaction = false;
                        capture.committed = true;
                        capture.commands += 1;
                    }
                    _ if capture.in_transaction => capture.commands += 1,
                    _ => {}
                },
                _ => {}
            }
        });
    }

    fn flush(&self) {}
}

impl SqlCapture {
    pub(super) fn begin() {
        assert!(SQL_CAPTURE.replace(Some(Self::default())).is_none());
    }

    pub(super) fn end() -> Self {
        SQL_CAPTURE
            .take()
            .expect("captured PostgreSQL driver events")
    }
}

#[derive(Default)]
pub(super) struct FallbackRows {
    title: u64,
    volume: u64,
}

impl Visit for FallbackRows {
    fn record_u64(&mut self, field: &Field, value: u64) {
        match field.name() {
            "title_rows" => self.title = value,
            "volume_rows" => self.volume = value,
            _ => {}
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}

struct FallbackLayer;

impl<S: Subscriber> Layer<S> for FallbackLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() == "comicpile::adoption_fallback_rows" {
            let mut rows = FallbackRows::default();
            event.record(&mut rows);
            FALLBACK_ROWS.with_borrow_mut(|out| out.push((rows.title, rows.volume)));
        }
    }
}

impl FallbackRows {
    // Both observers are process-wide, but each records into the calling
    // test thread's own buffer, so a concurrent test in this binary cannot
    // add rows to another test's capture. A thread-scoped subscriber raced
    // with that concurrent test: whichever thread registered the event
    // callsite first could cache "never" before this subscriber existed, so
    // the event was dropped. No production bind values or row contents are
    // recorded.
    pub(super) fn install() {
        log::set_logger(&FallbackRowRecorder).expect("install PostgreSQL event recorder");
        log::set_max_level(log::LevelFilter::Debug);
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(FallbackLayer))
            .expect("install fallback row observer");
    }

    pub(super) fn take() -> Vec<(u64, u64)> {
        FALLBACK_ROWS.with_borrow_mut(std::mem::take)
    }
}
