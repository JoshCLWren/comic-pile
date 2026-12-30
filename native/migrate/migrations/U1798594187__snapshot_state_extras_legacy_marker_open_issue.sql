-- #8274 is closed but the second-release column drop has not landed yet.
-- Keep the R1 exemption attached to the open epic until that drop ships.
COMMENT ON COLUMN public.snapshot_state_extras.value IS
    'legacy: #7590 second release drops this column after the typed path is live (first release #8274)';
