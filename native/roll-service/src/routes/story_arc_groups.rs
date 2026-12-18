//! Route registration for the `story_arc_groups` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #5960: story arcs are provider evidence, not a reading order. The
    // create operation is an explicit, reviewed Reading List write.
    router.merge(story_arc_groups::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::story_arc_groups::contract_routes().into_openapi()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn story_arc_operations_are_registered_from_their_handlers() {
        let doc = serde_json::to_value(openapi()).unwrap();
        let mut operations = Vec::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                assert_eq!(operation["tags"][0], "storyArcGroups", "{method} {path}");
                assert!(operation["security"][0].get("HTTPBearer").is_some());
                operations.push(format!(
                    "{method} {path} {}",
                    operation["operationId"].as_str().unwrap()
                ));
            }
        }
        operations.sort();
        assert_eq!(
            operations,
            [
                "get /api/v2/storyArcGroups list_story_arc_groups",
                "post /api/v2/storyArcGroups:createReadingList create_reading_list_from_story_arc",
            ]
        );
    }
}
