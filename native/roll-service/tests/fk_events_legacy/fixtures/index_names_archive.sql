SELECT indexname FROM pg_indexes WHERE tablename = 'reader_history_events_archive' AND indexname LIKE 'idx_rhe%'
