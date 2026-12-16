//! Stored-cover usability and the canonical display normalization for the
//! creator showcase (#7223).
//!
//! Comic Vine gamespot uploads serve one asset under several size segments;
//! every ranked scene judges cover distinctness on the normalized display URL
//! so two provider size aliases of one artwork can never count as two covers.
//! The rule mirrors the frontend `coverUrlForDisplay(url, 'compact')` and the
//! ambient cover pool's pre-dedupe normalization exactly. This module never
//! proxies, fetches or rehosts image bytes.

/// A stored cover is usable when it is a non-blank URL.
pub(super) fn usable_cover(url: Option<&String>) -> Option<&str> {
    url.map(|url| url.trim()).filter(|url| !url.is_empty())
}

/// The Comic Vine host whose uploads serve one asset under several size
/// segments (#7223).
const COMICVINE_COVER_HOST: &str = "comicvine.gamespot.com";
/// Path segments naming one rendition of the same asset, mirroring the
/// frontend `RESIZABLE_SEGMENTS` in `utils/coverImageSource.ts`. Avatar crops
/// (`square_avatar`, `square_small`) are deliberately not resizable covers.
const RESIZABLE_COVER_SEGMENTS: [&str; 4] =
    ["original", "scale_large", "scale_medium", "scale_small"];
/// The rendition every compact cover surface displays (#7223).
const DISPLAY_COVER_SEGMENT: &str = "scale_small";

/// The normalized display URL of one stored cover (#7223): Comic Vine
/// gamespot uploads serve the same asset under `original`, `scale_large`,
/// `scale_medium` and `scale_small` segments, and every one of them displays
/// as `scale_small` — the URL `coverUrlForDisplay(url, 'compact')` renders,
/// exactly what the ambient cover pool normalizes before its own dedupe.
/// Two size aliases of one asset therefore normalize to one value and cannot
/// count as two distinct covers. Every other URL (other providers, crops,
/// query strings, fragments) keeps its exact stored value; this never invents
/// a transform for a source it does not control.
pub(super) fn display_cover_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return url.to_owned();
    }
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if !rest[..host_end].eq_ignore_ascii_case(COMICVINE_COVER_HOST) {
        return url.to_owned();
    }
    let path_and_tail = &rest[host_end..];
    let tail_start = path_and_tail
        .find(['?', '#'])
        .unwrap_or(path_and_tail.len());
    let (path, tail) = path_and_tail.split_at(tail_start);
    let segments: Vec<&str> = path.split('/').collect();
    let Some(uploads_at) = segments.iter().position(|segment| *segment == "uploads") else {
        return url.to_owned();
    };
    let Some(variant_at) = segments[uploads_at + 1..]
        .iter()
        .position(|segment| RESIZABLE_COVER_SEGMENTS.contains(segment))
        .map(|offset| uploads_at + 1 + offset)
    else {
        return url.to_owned();
    };
    if segments[variant_at] == DISPLAY_COVER_SEGMENT {
        return url.to_owned();
    }
    // Rebuild the URL byte-exactly outside the rewritten size segment; the
    // query string and fragment keep their exact stored values.
    let prefix_len = url.len() - rest.len() + host_end;
    let mut normalized = String::with_capacity(url.len());
    normalized.push_str(&url[..prefix_len]);
    for (index, segment) in segments.iter().enumerate() {
        if index > 0 {
            normalized.push('/');
        }
        if index == variant_at {
            normalized.push_str(DISPLAY_COVER_SEGMENT);
        } else {
            normalized.push_str(segment);
        }
    }
    normalized.push_str(tail);
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str =
        "https://comicvine.gamespot.com/a/uploads/original/1300/13001/12345-cover.jpg";

    #[test]
    fn every_size_segment_of_one_asset_normalizes_to_the_display_url() {
        let display =
            "https://comicvine.gamespot.com/a/uploads/scale_small/1300/13001/12345-cover.jpg";
        for segment in ["original", "scale_large", "scale_medium"] {
            let url = format!(
                "https://comicvine.gamespot.com/a/uploads/{segment}/1300/13001/12345-cover.jpg"
            );
            assert_eq!(display_cover_url(&url), display, "{segment}");
        }
        // The display rendition itself is already normalized.
        assert_eq!(display_cover_url(display), display);
        // All four aliases collapse to one distinct value.
        let distinct: std::collections::HashSet<String> =
            ["original", "scale_large", "scale_medium", "scale_small"]
                .iter()
                .map(|segment| {
                    display_cover_url(&format!(
                    "https://comicvine.gamespot.com/a/uploads/{segment}/1300/13001/12345-cover.jpg"
                ))
                })
                .collect();
        assert_eq!(distinct.len(), 1);
    }

    #[test]
    fn host_scheme_and_segment_matching_follow_the_frontend_rule() {
        // Case-insensitive scheme and host.
        assert_eq!(
            display_cover_url("HTTPS://COMICVINE.GAMESPOT.COM/a/uploads/original/1/x.jpg"),
            "HTTPS://COMICVINE.GAMESPOT.COM/a/uploads/scale_small/1/x.jpg"
        );
        // A lookalike host is never rewritten.
        let lookalike = "https://comicvine.gamespot.com.evil.test/a/uploads/original/1/x.jpg";
        assert_eq!(display_cover_url(lookalike), lookalike);
        // Other providers, including the comicvine.example fixture origin,
        // keep their exact stored value.
        for url in [
            "https://img.example.test/covers/a.jpg",
            "https://comicvine.example/medium/4000-42.jpg",
            "https://comicvine.example/original/4000-42.jpg",
        ] {
            assert_eq!(display_cover_url(url), url);
        }
        // Avatar crops are not resizable covers.
        let crop = "https://comicvine.gamespot.com/a/uploads/square_avatar/1/x.jpg";
        assert_eq!(display_cover_url(crop), crop);
        // No uploads segment: untouched.
        let plain = "https://comicvine.gamespot.com/original/1/x.jpg";
        assert_eq!(display_cover_url(plain), plain);
        // Non-http schemes and scheme-less values pass through.
        for url in [
            "data:image/svg+xml;utf8,<svg/>",
            "//comicvine.gamespot.com/a/uploads/original/1/x.jpg",
            "/covers/a.jpg",
        ] {
            assert_eq!(display_cover_url(url), url);
        }
    }

    #[test]
    fn query_strings_fragments_and_port_suffixes_keep_their_exact_values() {
        let with_query = "https://comicvine.gamespot.com/a/uploads/original/1/x.jpg?width=200";
        assert_eq!(
            display_cover_url(with_query),
            "https://comicvine.gamespot.com/a/uploads/scale_small/1/x.jpg?width=200"
        );
        let with_fragment = "https://comicvine.gamespot.com/a/uploads/scale_medium/1/x.jpg#top";
        assert_eq!(
            display_cover_url(with_fragment),
            "https://comicvine.gamespot.com/a/uploads/scale_small/1/x.jpg#top"
        );
        // A ported host is not the canonical host; nothing is rewritten.
        let ported = "https://comicvine.gamespot.com:8443/a/uploads/original/1/x.jpg";
        assert_eq!(display_cover_url(ported), ported);
    }

    #[test]
    fn the_first_resizable_segment_after_uploads_wins() {
        // Mirrors coverUrlForDisplay: the first resizable segment after the
        // first `uploads` segment is the rendition, even with an intermediate
        // crop-like segment between them.
        assert_eq!(
            display_cover_url("https://comicvine.gamespot.com/a/uploads/extra/original/1/x.jpg"),
            "https://comicvine.gamespot.com/a/uploads/extra/scale_small/1/x.jpg"
        );
    }

    #[test]
    fn usable_cover_rejects_blank_and_missing_urls() {
        let padded = "  https://img/a.jpg ".to_string();
        assert_eq!(usable_cover(Some(&padded)), Some("https://img/a.jpg"));
        let blank = "   ".to_string();
        assert_eq!(usable_cover(Some(&blank)), None);
        assert_eq!(usable_cover(None), None);
    }
}
