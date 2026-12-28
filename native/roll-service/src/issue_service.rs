pub(crate) async fn is_issue_merged_and_valid(
    tx: &Transaction<'_>,
    issue_id: i32,
) -> Result<bool, ApiError> {
    // Check if the issue has been merged (merged_into_issue_id is set)
    let merged_issue_row = tx
        .query_one(
            "SELECT merged_into_issue_id FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?;
    
    if merged_issue_row.is_none() {
        return Ok(false);
    }
    
    let merged_issue_id = merged_issue_row.get(0);
    
    // If merged_into_issue_id is NULL, it's not merged
    if merged_issue_id.is_none() {
        return Ok(false);
    }
    
    // Check that the target issue exists and is not merged itself
    let target_issue_row = tx
        .query_one(
            "SELECT 1 FROM issues WHERE id = $1 AND merged_into_issue_id IS NULL",
            &[&merged_issue_id.unwrap()],
        )
        .await
        .map_err(db::query_error)?;
    
    Ok(true)
}