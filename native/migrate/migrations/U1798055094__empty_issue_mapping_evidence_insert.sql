-- #7940: CBL adoption writes thousands of new issue mappings with empty
-- evidence. For new mappings the empty typed evidence row already represents
-- the source document: the evidence columns are nullable and the child
-- tables have no rows. Avoid clearing children and rewriting dozens of NULL
-- columns for each newly inserted empty mapping. Updates (including clearing
-- previously populated evidence), nonempty evidence and conflicts retain the
-- full existing synchronization path.
CREATE OR REPLACE FUNCTION public.mapping_evidence_issue_mapping_trigger()
RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' AND NEW.evidence_json::JSONB = '{}'::JSONB THEN
        INSERT INTO public.mapping_evidence (issue_identity_mapping_id)
        VALUES (NEW.id)
        ON CONFLICT (issue_identity_mapping_id) WHERE issue_identity_mapping_id IS NOT NULL
        DO NOTHING;
        IF FOUND THEN
            RETURN NULL;
        END IF;
    END IF;

    PERFORM public.mapping_evidence_sync_issue_mapping(NEW.id, NEW.evidence_json::JSONB);
    RETURN NULL;
END
$$;
