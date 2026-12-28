-- #7590: repoint the reader_history_records.row_data legacy exemption at the
-- open epic. #7657 (the drop step) is closed but the column still exists, and
-- the schema guard rejects exemptions that name closed issues. The actual drop
-- remains tracked under #7590.
COMMENT ON COLUMN public.reader_history_records.row_data IS 'legacy: #7590';
