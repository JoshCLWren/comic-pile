use super::*;

fn volumes(values: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    values
        .iter()
        .map(|(p, v)| ((*p).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn auto_scope_uses_sole_volume_or_falls_back_to_thread() {
    let sole = volumes(&[("comicvine", "156647")]);
    assert_eq!(
        resolve_scope(&ScopeRequest::Auto, None, &sole).expect("sole volume"),
        EffectiveScope::Volume(("comicvine".into(), "156647".into()))
    );
    assert_eq!(
        resolve_scope(&ScopeRequest::Auto, None, &BTreeSet::new()).expect("unmapped"),
        EffectiveScope::Thread
    );
}

#[test]
fn auto_scope_rejects_ambiguous_mixed_volumes() {
    let mixed = volumes(&[("comicvine", "156647"), ("comicvine", "999001")]);
    let error = resolve_scope(&ScopeRequest::Auto, None, &mixed).expect_err("ambiguous");
    assert!(error.contains("multiple confirmed volumes"), "{error}");
    assert_eq!(
        resolve_scope(&ScopeRequest::Thread, None, &mixed).expect("thread scope"),
        EffectiveScope::Thread
    );
}

#[test]
fn supplied_volume_must_match_the_sole_confirmed_volume_exactly() {
    let sole = volumes(&[("comicvine", "156647")]);
    let supplied = ("comicvine".to_string(), "999001".to_string());
    let error = resolve_scope(&ScopeRequest::Auto, Some(&supplied), &sole).expect_err("mismatch");
    assert!(error.contains("does not match"), "{error}");
    let exact = ("comicvine".to_string(), "156647".to_string());
    assert_eq!(
        resolve_scope(&ScopeRequest::Volume, Some(&exact), &sole).expect("exact"),
        EffectiveScope::Volume(exact)
    );
    let error = resolve_scope(&ScopeRequest::Volume, None, &BTreeSet::new()).expect_err("unmapped");
    assert!(error.contains("no confirmed volume"), "{error}");
}

#[test]
fn scope_and_thread_validation_are_explicit() {
    assert_eq!(parse_scope(None).expect("default"), ScopeRequest::Auto);
    assert_eq!(
        parse_scope(Some(" volume ")).expect("volume"),
        ScopeRequest::Volume
    );
    assert_eq!(
        parse_scope(Some("title")).expect_err("bad").status(),
        axum::http::StatusCode::BAD_REQUEST
    );
    assert_eq!(
        validate_thread_id(0).expect_err("zero").status(),
        axum::http::StatusCode::BAD_REQUEST
    );
}

#[test]
fn supplied_volume_is_bounded_before_any_transaction() {
    assert_eq!(parse_supplied_volume(None).expect("absent"), None);
    assert_eq!(
        parse_supplied_volume(Some(" 4050-0156647 ")).expect("normalized"),
        Some(("comicvine".to_string(), "156647".to_string()))
    );
    // Exactly at the varchar(100) limit is accepted; one past it is a
    // 400, not a database 500 at INSERT time.
    let at_limit = "9".repeat(100);
    assert!(parse_supplied_volume(Some(&at_limit)).is_ok());
    let over_limit = "9".repeat(101);
    assert_eq!(
        parse_supplied_volume(Some(&over_limit))
            .expect_err("over limit")
            .status(),
        axum::http::StatusCode::BAD_REQUEST
    );
    assert_eq!(
        parse_supplied_volume(Some("   "))
            .expect_err("blank")
            .status(),
        axum::http::StatusCode::BAD_REQUEST
    );
    // The provider column is varchar(50); a confirmed identity carried
    // by the thread must be bounded the same way.
    let long_provider = ("p".repeat(51), "156647".to_string());
    assert_eq!(
        validate_volume_key(&long_provider)
            .expect_err("provider over limit")
            .status(),
        axum::http::StatusCode::BAD_REQUEST
    );
}
