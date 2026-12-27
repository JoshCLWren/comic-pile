-- #7776 closed before the threads.manual_creator_credits JSON column was
-- dropped. The debt remains (typed table is step 1; column drop is pending),
-- so point the exemption at the open schema-defaults epic until the drop lands.
COMMENT ON COLUMN public.threads.manual_creator_credits IS 'legacy: #7590';
