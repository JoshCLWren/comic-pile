SELECT c.id::bigint,
           (CASE WHEN btrim(lower(c.status)) = 'read' THEN 1
                 WHEN btrim(lower(c.status)) = "unread" THEN 2
                 ELSE 0 END)::smallint,
           lr.rating, lr.rated_at