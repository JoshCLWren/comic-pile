use super::*;

// ---------------------------------------------------------------------------
// Reader-safe public projections (mirror app/services/cbl_source_public.py)
// ---------------------------------------------------------------------------

pub(super) fn is_filesystem_location(value: &str) -> bool {
    value.starts_with('/') || value.starts_with("file:") || value.starts_with("mnt/")
}

pub(crate) fn public_cbl_repository(repository: &str) -> String {
    let normalized = repository.trim().replace('\\', "/");
    if !is_filesystem_location(&normalized) {
        return repository.to_string();
    }
    if normalized.trim_end_matches('/').ends_with(MIRROR_NAME)
        || normalized.contains(MIRROR_PATH_MARKER)
    {
        return PUBLIC_REPOSITORY.to_string();
    }
    PUBLIC_REPOSITORY_FALLBACK.to_string()
}

pub(crate) fn public_cbl_source_path(source_path: &str) -> String {
    let normalized = source_path.trim().replace('\\', "/");
    if normalized.is_empty() {
        return source_path.to_string();
    }
    let marker = format!("{MIRROR_NAME}/");
    if let Some(index) = normalized.find(&marker) {
        let rest = &normalized[index + marker.len()..];
        return if rest.is_empty() {
            MIRROR_NAME.to_string()
        } else {
            rest.to_string()
        };
    }
    if is_filesystem_location(&normalized) {
        let file_name = normalized.rsplit('/').next().unwrap_or("");
        return if file_name.is_empty() {
            PUBLIC_REPOSITORY_FALLBACK.to_string()
        } else {
            file_name.to_string()
        };
    }
    source_path.to_string()
}

pub(crate) fn public_cbl_source_ref(repository: &str, source_path: &str) -> String {
    format!(
        "{}:{}",
        public_cbl_repository(repository),
        public_cbl_source_path(source_path)
    )
}

/// Escape SQL `LIKE` metacharacters in a literal search term.
///
/// Mirrors `cbl_catalog::escape_like` so discover search matches literal `%`,
/// `_`, and `\` characters the same way as catalog browsing (#5485).
pub(super) fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
