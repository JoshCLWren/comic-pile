//! Query parameter schemas for the threads collection read.
//!
//! The `GET /api/v2/threads` handler validates the `sort`, `order_by`,
//! `collection` and `browse` values at runtime; the enums publish the
//! accepted sets in the generated OpenAPI schema so the frontend contract,
//! derived from that schema, stays constrained (#6756).

/// Sort tokens accepted by the threads collection read.
#[derive(utoipa::ToSchema)]
pub enum ThreadSortParam {
    #[schema(rename = "position")]
    Position,
    #[schema(rename = "title")]
    Title,
    #[schema(rename = "created")]
    Created,
}

/// Collection selector tokens for `GET /api/v2/threads`.
#[derive(utoipa::ToSchema)]
pub enum ThreadCollectionParam {
    #[schema(rename = "active")]
    Active,
    #[schema(rename = "completed")]
    Completed,
    #[schema(rename = "excluded")]
    Excluded,
    #[schema(rename = "stale")]
    Stale,
}

/// Queue browse filter tokens for `GET /api/v2/threads`.
#[derive(utoipa::ToSchema)]
pub enum ThreadBrowseParam {
    #[schema(rename = "all")]
    All,
    #[schema(rename = "unmapped")]
    Unmapped,
    #[schema(rename = "missing_cover")]
    MissingCover,
    #[schema(rename = "upcoming")]
    Upcoming,
    #[schema(rename = "blocked")]
    Blocked,
    #[schema(rename = "ready")]
    Ready,
}

#[cfg(test)]
mod tests {
    use crate::openapi::canonical_openapi;
    use serde_json::json;

    /// #6756: the `GET /api/v2/threads` query contract keeps the sort,
    /// order_by, collection and browse values constrained in the published
    /// schema, so the frontend alias cannot widen them to `string`.
    #[test]
    fn threads_collection_query_params_publish_their_enum_values() {
        let document = serde_json::to_value(canonical_openapi()).expect("canonical OpenAPI");
        let operation = &document["paths"]["/api/v2/threads"]["get"];
        let params = operation["parameters"]
            .as_array()
            .expect("query parameters");
        for (name, schema) in [
            ("sort", "ThreadSortParam"),
            ("order_by", "ThreadSortParam"),
            ("collection", "ThreadCollectionParam"),
            ("browse", "ThreadBrowseParam"),
        ] {
            let param = params
                .iter()
                .find(|param| param["name"] == name)
                .unwrap_or_else(|| panic!("missing query parameter {name}"));
            let expected = format!("#/components/schemas/{schema}");
            assert_eq!(param["schema"]["$ref"], json!(expected));
        }
        let schemas = &document["components"]["schemas"];
        assert_eq!(
            schemas["ThreadSortParam"]["enum"],
            json!(["position", "title", "created"])
        );
        assert_eq!(
            schemas["ThreadCollectionParam"]["enum"],
            json!(["active", "completed", "excluded", "stale"])
        );
        assert_eq!(
            schemas["ThreadBrowseParam"]["enum"],
            json!([
                "all",
                "unmapped",
                "missing_cover",
                "upcoming",
                "blocked",
                "ready"
            ])
        );
    }
}
