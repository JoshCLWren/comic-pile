SELECT indexname FROM pg_indexes WHERE tablename = 'events' AND indexname LIKE 'idx_events%'
