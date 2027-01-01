use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::models::Issue;
use crate::models::Credit;
use crate::models::Rating;

#[derive(Serialize, Deserialize)]
pub struct DetailResponse {
    pub issue: Issue,
    pub credits: Vec<Credit>,
    pub ratings: Vec<Rating>,
}

pub async fn get_detail(
    issue_id: i32,
    page: i32,
    page_size: i32,
) -> Result<DetailResponse, Box<dyn std::error::Error>> {
    // Use SQL aggregation to reduce data transfer
    let mut conn = crate::db::pool().await?;
    
    // Get the issue
    let issue = sqlx::query_as!(
        Issue,
        "SELECT * FROM issues WHERE id = $1",
        issue_id
    )
    .fetch_one(&mut conn)
    .await?;
    
    // Get paginated credits with efficient pagination
    let credits = sqlx::query_as!(
        Credit,
        "SELECT * FROM credits WHERE issue_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3",
        issue_id,
        page_size,
        (page - 1) * page_size
    )
    .fetch_all(&mut conn)
    .await?;
    
    // Get paginated ratings with efficient pagination
    let ratings = sqlx::query_as!(
        Rating,
        "SELECT * FROM ratings WHERE issue_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3",
        issue_id,
        page_size,
        (page - 1) * page_size
    )
    .fetch_all(&mut conn)
    .await?;
    
    Ok(DetailResponse {
        issue,
        credits,
        ratings,
    })
}