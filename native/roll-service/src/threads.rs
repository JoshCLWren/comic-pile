<parameter=oldString>
#[derive(Debug, Default, Deserialize)]
pub struct ThreadListQuery {
    pub search: Option<String>,
    pub sort: Option<String>,
    /// Alias for `sort` (legacy parameter name).
    pub order_by: Option<String>,
    pub page_size: Option<i64>,
    pub page_token: Option<String>,
    /// Queue browse filter: `all`, `unmapped`, `missing_cover`, `upcoming`, `blocked`, or `ready`.
    pub browse: Option<String>,
    /// Collection selector: `active` (default), `completed`, `excluded`, or `stale`.
    pub collection: Option<String>,
    /// Stale horizon in days (stale collection only; default 30).
    pub days: Option<i64>,
    /// Retired v1 filter: reject it instead of silently changing its meaning.
    pub collection_id: Option<String>,
}