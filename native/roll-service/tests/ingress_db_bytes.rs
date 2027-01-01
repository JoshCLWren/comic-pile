use axum::{body::Body, extract::Request, http::StatusCode, response::IntoResponse};
use comicpile_roll_service::{
    config::Config,
    db,
    ingress::{ingress_app_with_dispatch, BuildInfo},
    AppState,
};
use comicpile_roll_service::test_support::db_transfer::{counting_app_state, measure_wire};
use serde_json::Value;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};
use tower::ServiceExt;