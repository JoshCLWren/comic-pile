use sea_orm::Sqlx;
use sea_orm::FromRow;

  // Define the aggregates structure
  #[derive(FromRow)]
  pub struct CreatorAggregates {
       pub id: i64,
       pub name: String,
       pub alias: String,
       pub owner_id: i64,
       pub rating_sum: i64,
       pub rating_count: i64,
       pub cover_id: Option<i64>,
       pub cover_index: i64,
       pub read_status: String,
       pub work_count: i64,
       pub avg_rating: f64,
       pub latest_rating: Option<i64>,
       pub high_rating_count: i64,
       pub low_rating_count: i64,
       pub read_count: i64,
       pub upcoming_count: i64,
       pub cover_count: i64,
   }

  // Function to get creator aggregates using an efficient SQL query
  pub async fn get_creator_aggregates(
      db: &Sqlx,
      creator_id: i64,
   ) -> Result<CreatorAggregates, ApiError> {
      let row = sqlx::query!(
          r#"
          SELECT
              c.id,
              c.name,
              c.alias,
              c.owner_id,
              c.rating_sum,
              c.rating_count,
              c.cover_id,
              c.cover_index,
              c.read_status,
              COUNT(w.id) AS work_count,
              AVG(r.rating) AS avg_rating,
              MAX(cr.rating) AS latest_rating,
              COUNT(DISTINCT CASE WHEN r.rating >= 4 THEN 1 END) AS high_rating_count,
              COUNT(DISTINCT CASE WHEN r.rating < 4 THEN 1 END) AS low_rating_count,
              (c.read_status = 'read')::int AS read_count,
              (c.read_status = 'upcoming')::int AS upcoming_count,
              (c.cover_id IS NOT NULL)::int AS cover_count
          FROM creators c
          LEFT JOIN works w ON w.creator_id = c.id
          LEFT JOIN ratings r ON r.creator_id = c.id
          LEFT JOIN covers cr ON cr.id = c.cover_id
          WHERE c.id = $1
          GROUP BY c.id, c.name, c.alias, c.owner_id, c.rating_sum, c.rating_count, c.cover_id, c.cover_index, c.read_status
          "#,
          creator_id
      )
      .fetch_one(db)
      .await
      .map_err(|e| {
          eprintln!("Database error: {}", e);
          ApiError::Internal("Database error".into())
      })?;

      Ok(CreatorAggregates {
          id: row.id,
          name: row.name,
          alias: row.alias,
          owner_id: row.owner_id,
          rating_sum: row.rating_sum,
          rating_count: row.rating_count,
          cover_id: row.cover_id,
          cover_index: row.cover_index,
          read_status: row.read_status,
          work_count: row.work_count,
          avg_rating: row.avg_rating,
          latest_rating: row.latest_rating,
          high_rating_count: row.high_rating_count,
          low_rating_count: row.low_rating_count,
          read_count: row.read_count,
          upcoming_count: row.upcoming_count,
          cover_count: row.cover_count,
      })
  }