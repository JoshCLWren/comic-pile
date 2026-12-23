/// Resolve canonical creator credits with fallback to legacy/provider-shaped
/// `person_credits` only when the higher-precedence source yields no usable
/// credit. Equivalent sources are never merged (so duplicates cannot double a
/// vote), and every entry keeps its stable provider id and normalized roles.
pub(crate) fn extract_credits(
    canonical: Option<&str>,
    legacy: Option<&str>,
    raw_provider: Option<&str>,
    purpose: CreditPurpose,
) -> Vec<CreatorCredit> {
    for source in [canonical, legacy, raw_provider] {
        let mut parsed = extract_credit_source(source);
        if matches!(purpose, CreditPurpose::Affinity) {
            parsed.retain(|credit| !credit.roles.is_empty());
        }
        if !parsed.is_empty() {
            return parsed;
        }
    }
    vec![]
}