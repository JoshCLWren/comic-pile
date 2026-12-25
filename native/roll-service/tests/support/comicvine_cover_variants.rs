//! ComicVine issue metadata key variants and the cover URL that the old JSON
//! projection gave for each. The typed-cover parity tests share this list
//! (#7875, #7876), so each reader is checked against the same cases.

use serde_json::{json, Value};

/// One metadata variant and the URL that the JSON projection gave for it.
pub fn variants() -> Vec<(Value, &'static str)> {
    let u = |name: &str| format!("https://cdn.test/{name}.jpg");
    vec![
        (json!({"image_url": u("top")}), "https://cdn.test/top.jpg"),
        (
            json!({"primary_image": u("primary")}),
            "https://cdn.test/primary.jpg",
        ),
        (
            json!({"image": {"original_url": u("original")}}),
            "https://cdn.test/original.jpg",
        ),
        (
            json!({"image": {"super_url": u("super")}}),
            "https://cdn.test/super.jpg",
        ),
        (
            json!({"raw_provider_payload": {"image": {"medium_url": u("raw-medium")}}}),
            "https://cdn.test/raw-medium.jpg",
        ),
        (
            json!({"raw_provider_payload": {"image_url": u("raw-top")}}),
            "https://cdn.test/raw-top.jpg",
        ),
        (
            json!({"raw_provider_payload": {"primary_image": u("raw-primary")}}),
            "https://cdn.test/raw-primary.jpg",
        ),
        (
            json!({"cover_image_url": u("cover")}),
            "https://cdn.test/cover.jpg",
        ),
        // An unsafe first candidate falls through to the next safe one.
        (
            json!({"image_url": "javascript:alert(1)", "image": {"original_url": u("safe")}}),
            "https://cdn.test/safe.jpg",
        ),
        // Padding is trimmed, as the JSON projection trimmed it.
        (
            json!({"image_url": format!("  {}  ", u("padded"))}),
            "https://cdn.test/padded.jpg",
        ),
        // The earlier key wins over `cover_image_url`.
        (
            json!({"image_url": u("first"), "cover_image_url": u("last")}),
            "https://cdn.test/first.jpg",
        ),
        // An empty first size falls through to the next size.
        (
            json!({"image": {"original_url": " ", "super_url": u("next-size")}}),
            "https://cdn.test/next-size.jpg",
        ),
    ]
}
