//! Cover source extraction for the bootstrap roll read model.

use serde_json::Value;

/// Mirror Python extract_cover_source: trim strings and skip absent, null,
/// non-string and empty values before falling back through stored image sizes.
/// URL validation remains separate, so an invalid nonempty source does not
/// silently select different artwork from a lower-priority field.
pub(crate) fn extract_cover_source(metadata: &Value) -> Option<&str> {
    fn nonempty(value: &Value) -> Option<&str> {
        value.as_str().map(str::trim).filter(|s| !s.is_empty())
    }
    let image_keys = [
        "original_url",
        "super_url",
        "screen_large_url",
        "medium_url",
        "screen_url",
        "small_url",
        "thumb_url",
        "tiny_url",
        "icon_url",
    ];
    ["image_url", "primary_image"]
        .iter()
        .filter_map(|key| metadata.get(key))
        .find_map(nonempty)
        .or_else(|| {
            let image = metadata.get("image")?;
            image_keys
                .iter()
                .filter_map(|key| image.get(key))
                .find_map(nonempty)
        })
        .or_else(|| {
            let raw = metadata.get("raw_provider_payload")?;
            let raw_image = raw.get("image");
            raw_image
                .and_then(|image| {
                    image_keys
                        .iter()
                        .filter_map(|key| image.get(key))
                        .find_map(nonempty)
                })
                .or_else(|| {
                    ["image_url", "primary_image"]
                        .iter()
                        .filter_map(|key| raw.get(key))
                        .find_map(nonempty)
                })
        })
}

#[cfg(test)]
mod cover_source_tests {
    use super::extract_cover_source;
    use serde_json::json;

    #[test]
    fn stored_image_sizes_follow_python_fallback_order() {
        for key in ["original_url", "super_url", "medium_url", "small_url"] {
            let mut metadata = json!({"image": {}});
            metadata["image"][key] = json!(" https://example.com/cover.jpg ");
            assert_eq!(
                extract_cover_source(&metadata),
                Some("https://example.com/cover.jpg")
            );
        }
        let metadata = json!({"image": {
            "original_url": null, "super_url": " ",
            "medium_url": "https://example.com/medium.jpg",
            "small_url": "https://example.com/small.jpg"
        }});
        assert_eq!(
            extract_cover_source(&metadata),
            Some("https://example.com/medium.jpg")
        );
    }

    #[test]
    fn empty_and_non_string_direct_fields_do_not_hide_stored_covers() {
        for value in [json!(null), json!(""), json!("  "), json!(23), json!({})] {
            let metadata = json!({"image_url": value, "primary_image": " https://example.com/primary.jpg ",
                                  "image": {"original_url": "https://example.com/nested.jpg"}});
            assert_eq!(
                extract_cover_source(&metadata),
                Some("https://example.com/primary.jpg")
            );
        }
        assert_eq!(
            extract_cover_source(&json!({"image_url": null, "primary_image": " ",
            "image": {"super_url": "https://example.com/super.jpg"}})),
            Some("https://example.com/super.jpg")
        );
        for metadata in [
            json!(null),
            json!({}),
            json!({"image": "bad"}),
            json!({"image": {"original_url": false}}),
        ] {
            assert_eq!(extract_cover_source(&metadata), None);
        }
    }

    #[test]
    fn first_nonempty_source_wins_even_before_url_validation() {
        let metadata = json!({"image_url": " invalid-source ",
            "primary_image": "https://example.com/primary.jpg",
            "image": {"original_url": "https://example.com/original.jpg"}});
        assert_eq!(extract_cover_source(&metadata), Some("invalid-source"));
        let metadata = json!({"image_url": " https://example.com/direct.jpg ",
            "primary_image": "https://example.com/primary.jpg"});
        assert_eq!(
            extract_cover_source(&metadata),
            Some("https://example.com/direct.jpg")
        );
    }
}
