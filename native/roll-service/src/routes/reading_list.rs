//! Route registration for the `reading_list` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the test-only backdate route is retired; no product v2
        // successor exists and no shipped caller uses it.
        .merge(reading_list::contract_routes().split_for_parts().0)
        .route(
            "/api/v2/reading-lists/{list_id}/sharedDefinition",
            get(crate::global_cbl::api::get_reading_list_shared_definition),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonment-previews",
            post(reading_abandonment::preview_abandonment),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments",
            get(reading_abandonment::list_abandonments)
                .post(reading_abandonment::commit_abandonment),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments/{operation_id}",
            delete(reading_abandonment::restore_abandonment),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::reading_abandonment::preview_reading_list_abandonment_documentation,
        crate::reading_abandonment::commit_reading_list_abandonment_documentation,
        crate::reading_abandonment::list_reading_list_abandonments_documentation,
        crate::reading_abandonment::restore_reading_list_abandonment_documentation,
    ),
    components(schemas(
        crate::reading_list::ReadingListEntryIntent,
        crate::reading_list::ReadingListEntry,
        crate::reading_list::ReadingList,
        crate::reading_list::ReadingListDependency,
        crate::reading_list::ReadingListBlockerExplanation,
        crate::reading_list::ReadingListReaderEntry,
        crate::reading_list::ReadingListReader,
        crate::reading_list::ReadingListWrite,
        crate::reading_list::ReadingListPredecessorChange,
        crate::reading_list_summary::ReadingListSummary,
        crate::reading_abandonment::AbandonmentRequest,
        crate::reading_abandonment::SharedCommitment,
        crate::reading_abandonment::AffectedList,
        crate::reading_abandonment::AbandonmentSeriesPreview,
        crate::reading_abandonment::AbandonmentPreview,
        crate::reading_abandonment::AbandonmentOperation,
        crate::reading_abandonment::AbandonmentOperationList,
    ))
)]
struct ReadingListDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = <ReadingListDoc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(crate::reading_list::contract_routes().into_openapi());
    doc
}

#[cfg(test)]
pub(crate) fn undocumented_v2_paths() -> &'static [&'static str] {
    &["/api/v2/reading-lists/memberships:check"]
}
