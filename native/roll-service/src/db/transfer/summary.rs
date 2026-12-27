//! Hourly database-byte totals by route (#7614).
//!
//! Vercel keeps runtime logs for one hour, so one line per hour with the top
//! routes still shows where the transfer went. The first request of a new hour
//! logs the totals of the hour before it. Nothing is stored outside memory.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

/// Routes kept per hour. Further routes add to one shared entry.
const MAX_ROUTES: usize = 200;
/// Routes named in the hourly line.
const TOP_ROUTES: usize = 5;
const OTHER_ROUTES: &str = "(other routes)";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteTotal {
    pub bytes: u64,
    pub requests: u64,
}

#[derive(Debug, Default)]
pub struct Hour {
    pub hour: u64,
    pub routes: HashMap<String, RouteTotal>,
}

impl Hour {
    /// Add one request. Returns the finished hour when `hour` starts a new one.
    pub fn record(&mut self, hour: u64, route: &str, bytes: u64) -> Option<Hour> {
        let finished = (hour != self.hour).then(|| {
            std::mem::replace(
                self,
                Hour {
                    hour,
                    routes: HashMap::new(),
                },
            )
        });
        let key = if self.routes.len() < MAX_ROUTES || self.routes.contains_key(route) {
            route
        } else {
            OTHER_ROUTES
        };
        let total = self.routes.entry(key.to_owned()).or_default();
        total.bytes = total.bytes.saturating_add(bytes);
        total.requests = total.requests.saturating_add(1);
        finished.filter(|hour| !hour.routes.is_empty())
    }

    /// The routes that read the most bytes, largest first.
    pub fn top(&self) -> Vec<(&str, RouteTotal)> {
        let mut routes: Vec<_> = self
            .routes
            .iter()
            .map(|(route, total)| (route.as_str(), *total))
            .collect();
        routes.sort_by(|a, b| b.1.bytes.cmp(&a.1.bytes).then(a.0.cmp(b.0)));
        routes.truncate(TOP_ROUTES);
        routes
    }

    pub fn bytes(&self) -> u64 {
        self.routes
            .values()
            .map(|total| total.bytes)
            .fold(0, u64::saturating_add)
    }
}

/// Add one request to this hour, and log the previous hour once it ends.
pub fn record(route: &str, bytes: u64) {
    static CURRENT: OnceLock<Mutex<Hour>> = OnceLock::new();
    let hour = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 3600);
    let finished = CURRENT
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record(hour, &route_key(route), bytes);
    if let Some(finished) = finished {
        let top = finished
            .top()
            .iter()
            .map(|(route, total)| format!("{route}={}B/{}req", total.bytes, total.requests))
            .collect::<Vec<_>>()
            .join(", ");
        tracing::info!(
            hour_start_unix = finished.hour * 3600,
            db_bytes = finished.bytes(),
            routes = finished.routes.len(),
            top_routes = %top,
            "database bytes for the last hour"
        );
    }
}

/// The route with numeric and UUID path segments replaced by `{id}`, so one
/// endpoint is one entry however many records it serves.
pub fn route_key(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            let numeric = !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit());
            if numeric || uuid::Uuid::parse_str(segment).is_ok() {
                "{id}"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// A coarse caller class from the User-Agent header. Never logs the header.
pub fn agent_class(user_agent: Option<&str>) -> &'static str {
    let Some(agent) = user_agent.map(str::to_ascii_lowercase) else {
        return "none";
    };
    if ["bot", "crawler", "spider", "headless", "playwright"]
        .iter()
        .any(|word| agent.contains(word))
    {
        "automation"
    } else if ["curl", "python", "node", "axios", "go-http", "reqwest", "wget"]
        .iter()
        .any(|word| agent.contains(word))
    {
        "script"
    } else if agent.contains("mozilla") {
        "browser"
    } else {
        "other"
    }
}
