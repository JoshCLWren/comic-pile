-- #7657: Drop reader_history_records.row_data column (legacy removal)
ALTER TABLE public.reader_history_records DROP COLUMN row_data;