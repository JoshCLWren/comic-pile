ALTER TABLE ONLY public.reading_plan_dependencies
    ADD CONSTRAINT reading_plan_dependencies_dependency_id_fkey FOREIGN KEY (dependency_id) REFERENCES public.dependencies(id) ON DELETE CASCADE;

--
-- Name: reading_plan_dependencies reading_plan_dependencies_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_dependencies
    ADD CONSTRAINT reading_plan_dependencies_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_issues reading_plan_issues_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT reading_plan_issues_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: reading_plan_issues reading_plan_issues_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT reading_plan_issues_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_external_identity_id_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: reading_plan_source_placements reading_plan_source_placements_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements
    ADD CONSTRAINT reading_plan_source_placements_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_source_placements reading_plan_source_placements_plan_source_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements
    ADD CONSTRAINT reading_plan_source_placements_plan_source_id_fkey FOREIGN KEY (plan_source_id) REFERENCES public.reading_plan_sources(id) ON DELETE CASCADE;

--
-- Name: reading_plan_sources reading_plan_sources_cbl_source_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_cbl_source_list_id_fkey FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE SET NULL;

--
-- Name: reading_plan_sources reading_plan_sources_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;

--
-- Name: reading_plan_sources reading_plan_sources_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: recommendation_contexts fk_recommendation_contexts_event_id_events; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recommendation_contexts
    ADD CONSTRAINT fk_recommendation_contexts_event_id_events FOREIGN KEY (event_id) REFERENCES public.events(id) ON DELETE CASCADE;

--
-- Name: revoked_tokens fk_revoked_tokens_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.revoked_tokens
    ADD CONSTRAINT fk_revoked_tokens_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: sessions fk_sessions_pending_issue_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT fk_sessions_pending_issue_id FOREIGN KEY (pending_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

--
-- Name: sessions sessions_pending_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_pending_thread_id_fkey FOREIGN KEY (pending_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

--
-- Name: sessions sessions_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: snapshots snapshots_event_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshots
    ADD CONSTRAINT snapshots_event_id_fkey FOREIGN KEY (event_id) REFERENCES public.events(id) ON DELETE CASCADE;

--
-- Name: snapshots snapshots_session_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshots
    ADD CONSTRAINT snapshots_session_id_fkey FOREIGN KEY (session_id) REFERENCES public.sessions(id) ON DELETE CASCADE;

--
-- Name: tag_assignments tag_assignments_tag_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_assignments
    ADD CONSTRAINT tag_assignments_tag_id_fkey FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;

--
-- Name: tags tags_owner_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tags
    ADD CONSTRAINT tags_owner_user_id_fkey FOREIGN KEY (owner_user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: taste_signals fk_taste_signal_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.taste_signals
    ADD CONSTRAINT fk_taste_signal_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: thread_external_series_mappings thread_external_series_mappings_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings
    ADD CONSTRAINT thread_external_series_mappings_external_identity_id_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

--
-- Name: thread_external_series_mappings thread_external_series_mappings_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings
    ADD CONSTRAINT thread_external_series_mappings_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: threads fk_threads_frontier_same_thread; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT fk_threads_frontier_same_thread FOREIGN KEY (id, next_unread_issue_id) REFERENCES public.issues(thread_id, id) DEFERRABLE INITIALLY DEFERRED;

--
-- Name: threads fk_threads_next_unread_issue_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT fk_threads_next_unread_issue_id FOREIGN KEY (next_unread_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

--
-- Name: threads fk_threads_queue_exclusion_group_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT fk_threads_queue_exclusion_group_id FOREIGN KEY (queue_exclusion_group_id) REFERENCES public.queue_exclusion_groups(id) ON DELETE SET NULL;

--
-- Name: threads threads_catalog_series_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT threads_catalog_series_id_fkey FOREIGN KEY (catalog_series_id) REFERENCES public.catalog_series(id) ON DELETE SET NULL;

--
-- Name: threads threads_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT threads_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id);

--
-- Name: user_preferences fk_user_preferences_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_preferences
    ADD CONSTRAINT fk_user_preferences_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: assign_event_owner(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.assign_event_owner() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
        DECLARE inferred_owner integer;
        BEGIN
            IF TG_OP = 'INSERT' THEN
                -- Legacy writers do not yet pass user_id. Most direct Mark Read,
                -- issue, and queue events already have an owned thread/issue.
                -- Deletions with no surviving references pass user_id explicitly.
                IF NEW.session_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM sessions WHERE id = NEW.session_id;
                ELSIF NEW.thread_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM threads WHERE id = NEW.thread_id;
                ELSIF NEW.issue_id IS NOT NULL THEN
                    SELECT t.user_id INTO inferred_owner
                    FROM issues i JOIN threads t ON t.id = i.thread_id
                    WHERE i.id = NEW.issue_id;
                ELSIF NEW.selected_thread_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM threads WHERE id = NEW.selected_thread_id;
                ELSIF NEW.source_roll_event_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM events WHERE id = NEW.source_roll_event_id;
                END IF;
                IF inferred_owner IS NOT NULL AND NEW.user_id IS NOT NULL
                   AND NEW.user_id <> inferred_owner THEN
                    RAISE EXCEPTION 'event owner conflicts with owning reference'
                        USING ERRCODE = '23514';
                END IF;
                NEW.user_id := COALESCE(NEW.user_id, inferred_owner);
                IF NEW.user_id IS NULL THEN
                    RAISE EXCEPTION 'event requires an owner or an owned reference'
                        USING ERRCODE = '23502';
                END IF;
            ELSE
                -- Ownership is established on insert and never inferred or
                -- reassigned later. A session-cleanup SET NULL must not
                -- attribute a preserved historical row, and a recorded owner
                -- must never move to a different reader.
                IF NEW.user_id IS DISTINCT FROM OLD.user_id THEN
                    RAISE EXCEPTION 'event ownership is immutable'
                        USING ERRCODE = '23514';
                END IF;
            END IF;
            -- A compound event may carry several references. The first
            -- determines a missing owner, but *every* existing reference
            -- must agree with that owner to prevent cross-reader linkage.
            -- Unattributed historical rows stay outside owner projections.
            IF NEW.user_id IS NOT NULL THEN
                IF EXISTS (
                    SELECT 1 FROM sessions s
                    WHERE s.id = NEW.session_id AND s.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM threads t
                    WHERE t.id = NEW.thread_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM issues i JOIN threads t ON t.id = i.thread_id
                    WHERE i.id = NEW.issue_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM threads t
                    WHERE t.id = NEW.selected_thread_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM events source
                    WHERE source.id = NEW.source_roll_event_id
                      AND source.user_id IS NOT NULL
                      AND source.user_id <> NEW.user_id
                ) THEN
                    RAISE EXCEPTION 'event references data owned by another user'
                        USING ERRCODE = '23514';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$;

-- ---------------------------------------------------------------------------
-- Evidence and deterministic conflict resolution. Only confirmed mappings
-- compete. User 1's single confirmed identity wins regardless of insertion
-- order; nonconfirmed user-1 evidence never displaces a confirmed mapping;
-- conflicting user-1 evidence (or competing other-user confirmations with no
-- user-1 decision) is retained as an unresolved conflict and mints no alias.
-- ---------------------------------------------------------------------------

CREATE TEMP TABLE comicvine_mapping_evidence ON COMMIT DROP AS
SELECT 'series'::character varying(10) AS scope,
       lower(btrim(t.title)) || '|v=' ||
           lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '')) ||
           '|p=' || lower(COALESCE(e.metadata_json ->> 'publisher', '')) AS alias_key,
       e.external_id, t.user_id, m.status
FROM public.thread_external_series_mappings m
JOIN public.external_identities e ON e.id = m.external_identity_id
JOIN public.threads t ON t.id = m.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
UNION ALL
SELECT 'issue'::character varying(10),
       lower(btrim(t.title)) || '|v=' ||
           lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '')) ||
           '|p=' || lower(COALESCE(e.metadata_json ->> 'publisher', '')) ||
           '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))),
       e.external_id, t.user_id, m.status
FROM public.issue_external_identity_mappings m
JOIN public.external_identities e ON e.id = m.external_identity_id
JOIN public.issues i ON i.id = m.issue_id
JOIN public.threads t ON t.id = i.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'issue';

CREATE TEMP TABLE comicvine_mapping_decisions ON COMMIT DROP AS
SELECT scope, alias_key,
       count(DISTINCT CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_confirmed_ids,
       count(DISTINCT CASE WHEN status = 'confirmed' THEN external_id END) AS confirmed_ids,
       min(CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_choice,
       min(CASE WHEN status = 'confirmed' THEN external_id END) AS any_choice,
       jsonb_agg(jsonb_build_object('user_id', user_id, 'external_id', external_id, 'status', status)
                 ORDER BY user_id, external_id, status) AS evidence
FROM comicvine_mapping_evidence
GROUP BY scope, alias_key;

DROP TABLE comicvine_mapping_decisions;
DROP TABLE comicvine_mapping_evidence;
END;
$$;

--
-- Name: idx_issue_duplicate_reconciliations_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_issue_duplicate_reconciliations_user ON public.issue_duplicate_reconciliations USING btree (user_id, applied_at DESC);

--
-- Name: idx_issues_merged_into_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_issues_merged_into_issue_id ON public.issues USING btree (merged_into_issue_id) WHERE (merged_into_issue_id IS NOT NULL);

--
-- Name: ix_catalog_commit_receipt_created_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_commit_receipt_created_at ON public.catalog_commit_receipts USING btree (created_at);

--
-- Name: ix_catalog_commit_receipt_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_commit_receipt_user_id ON public.catalog_commit_receipts USING btree (user_id);

--
-- Name: ix_catalog_issues_catalog_series; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_issues_catalog_series ON public.catalog_issues USING btree (catalog_series_id);

--
-- Name: ix_catalog_issues_external_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_issues_external_identity ON public.catalog_issues USING btree (canonical_external_identity_id);

--
-- Name: ix_catalog_series_external_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_series_external_identity ON public.catalog_series USING btree (canonical_external_identity_id);

--
-- Name: ix_cbl_adoption_receipt_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_adoption_receipt_plan_id ON public.cbl_adoption_receipts USING btree (plan_id);

--
-- Name: ix_cbl_replacement_snapshot_lookup; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_replacement_snapshot_lookup ON public.custom_cbl_replacement_snapshots USING btree (user_id, list_id, id DESC);

--
-- Name: ix_cbl_source_entry_issue_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_entry_issue_identity ON public.cbl_source_entries USING btree (external_issue_identity_id);

--
-- Name: ix_cbl_source_entry_list_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_entry_list_id ON public.cbl_source_entries USING btree (list_id);

--
-- Name: ix_cbl_source_entry_series_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_entry_series_identity ON public.cbl_source_entries USING btree (external_series_identity_id);

--
-- Name: ix_cbl_source_list_active_path; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_active_path ON public.cbl_source_lists USING btree (active, source_path text_pattern_ops);

--
-- Name: ix_cbl_source_list_name_trgm; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_name_trgm ON public.cbl_source_lists USING gin (name public.gin_trgm_ops);

--
-- Name: ix_cbl_source_list_source_active; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_source_active ON public.cbl_source_lists USING btree (source_id, active);

--
-- Name: ix_cbl_source_list_source_path_trgm; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_source_path_trgm ON public.cbl_source_lists USING gin (source_path public.gin_trgm_ops);

--
-- Name: ix_collection_exclusions_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_collection_exclusions_user_id ON public.collection_exclusions USING btree (user_id);

--
-- Name: ix_continuity_plans_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_plans_user_id ON public.continuity_plans USING btree (user_id);

--
-- Name: ix_continuity_rule_selected_members_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rule_selected_members_issue_id ON public.continuity_rule_selected_members USING btree (issue_id);

--
-- Name: ix_continuity_rule_selected_members_rule_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rule_selected_members_rule_id ON public.continuity_rule_selected_members USING btree (rule_id);

--
-- Name: ix_continuity_rules_source; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rules_source ON public.continuity_rules USING btree (user_id, source_type, source_id);

--
-- Name: ix_continuity_rules_target; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rules_target ON public.continuity_rules USING btree (user_id, target_type, target_id);

--
-- Name: ix_continuity_rules_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rules_user_id ON public.continuity_rules USING btree (user_id);

--
-- Name: ix_custom_cbl_entries_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_entries_issue ON public.custom_cbl_entries USING btree (issue_id);

--
-- Name: ix_custom_cbl_entries_list; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_entries_list ON public.custom_cbl_entries USING btree (list_id);

--
-- Name: ix_custom_cbl_lists_user_updated; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_lists_user_updated ON public.custom_cbl_lists USING btree (user_id, updated_at);

--
-- Name: ix_custom_cbl_overlap_decisions_list; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_overlap_decisions_list ON public.custom_cbl_overlap_decisions USING btree (list_id);

--
-- Name: ix_custom_cbl_overlap_decisions_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_overlap_decisions_user ON public.custom_cbl_overlap_decisions USING btree (user_id);

--
-- Name: ix_custom_cbl_source_link_source_list; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_source_link_source_list ON public.custom_cbl_source_links USING btree (cbl_source_list_id);

--
-- Name: ix_delivery_record_source; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_delivery_record_source ON public.delivery_records USING btree (source_repository);

--
-- Name: ix_delivery_record_target; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_delivery_record_target ON public.delivery_records USING btree (target_repository);

--
-- Name: ix_dependencies_target_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependencies_target_issue_id ON public.dependencies USING btree (target_issue_id);

--
-- Name: ix_dependency_group_memberships_group_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_group_id ON public.dependency_group_memberships USING btree (group_id);

--
-- Name: ix_dependency_group_memberships_group_order; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_group_order ON public.dependency_group_memberships USING btree (group_id, sequence_order);

--
-- Name: ix_dependency_group_memberships_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_issue_id ON public.dependency_group_memberships USING btree (issue_id);

--
-- Name: ix_dependency_group_memberships_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_thread_id ON public.dependency_group_memberships USING btree (thread_id);

--
-- Name: ix_dependency_groups_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_groups_user_id ON public.dependency_groups USING btree (user_id);

--
-- Name: ix_event_session_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_id ON public.events USING btree (session_id);

--
-- Name: ix_event_session_latest_action; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_latest_action ON public.events USING btree (session_id, "timestamp" DESC, id DESC);

--
-- Name: ix_event_session_type_die_after; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_type_die_after ON public.events USING btree (session_id, type, die_after);

--
-- Name: ix_event_session_type_timestamp; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_type_timestamp ON public.events USING btree (session_id, type, "timestamp");

--
-- Name: ix_event_source_roll_event_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_source_roll_event_id ON public.events USING btree (source_roll_event_id);

--
-- Name: ix_event_timestamp; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_timestamp ON public.events USING btree ("timestamp");

--
-- Name: ix_event_type_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_type_issue_id ON public.events USING btree (type, issue_id);

--
-- Name: ix_event_user_timestamp_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_user_timestamp_id ON public.events USING btree (user_id, "timestamp" DESC, id DESC);

--
-- Name: ix_events_user_dice_command_key; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX ix_events_user_dice_command_key ON public.events USING btree (user_id, ((context ->> 'dice_command_key'::text))) WHERE ((context ->> 'dice_command_key'::text) IS NOT NULL);

--
-- Name: ix_external_identity_metadata_jsonb_path; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_external_identity_metadata_jsonb_path ON public.external_identities USING gin (((metadata_json)::jsonb) jsonb_path_ops);

--
-- Name: ix_external_identity_provider_type; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_external_identity_provider_type ON public.external_identities USING btree (provider, entity_type);

--
-- Name: ix_failed_login_ip_time; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_failed_login_ip_time ON public.failed_login_attempts USING btree (ip_address, attempted_at);

--
-- Name: ix_failed_login_username_time; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_failed_login_username_time ON public.failed_login_attempts USING btree (username, attempted_at);

--
-- Name: ix_issue_catalog_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_catalog_issue ON public.issues USING btree (catalog_issue_id);

--
-- Name: ix_issue_external_identity_external_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_external_identity_external_id ON public.issue_external_identity_mappings USING btree (external_identity_id);

--
-- Name: ix_issue_external_identity_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_external_identity_issue_id ON public.issue_external_identity_mappings USING btree (issue_id);

--
-- Name: ix_issue_metadata_correction_created_by; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_metadata_correction_created_by ON public.issue_metadata_corrections USING btree (created_by);

--
-- Name: ix_issue_metadata_correction_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_metadata_correction_issue_id ON public.issue_metadata_corrections USING btree (issue_id);

--
-- Name: ix_issue_read_operation_items_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_read_operation_items_issue_id ON public.issue_read_operation_items USING btree (issue_id);

--
-- Name: ix_issue_read_operation_items_operation_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_read_operation_items_operation_id ON public.issue_read_operation_items USING btree (operation_id);

--
-- Name: ix_issue_read_operations_user_created; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_read_operations_user_created ON public.issue_read_operations USING btree (user_id, created_at DESC, id DESC);

--
-- Name: ix_issue_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_thread_id ON public.issues USING btree (thread_id);

--
-- Name: ix_issue_thread_is_read; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_thread_is_read ON public.issues USING btree (thread_id, status);

--
-- Name: ix_password_reset_tokens_expires_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_password_reset_tokens_expires_at ON public.password_reset_tokens USING btree (expires_at);

--
-- Name: ix_password_reset_tokens_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_password_reset_tokens_user_id ON public.password_reset_tokens USING btree (user_id);

--
-- Name: ix_perf_metric_timestamp; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metric_timestamp ON public.performance_metrics USING btree ("timestamp");

--
-- Name: ix_perf_metric_type_cold; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metric_type_cold ON public.performance_metrics USING btree (metric_type, cold);

--
-- Name: ix_perf_metrics_cold; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metrics_cold ON public.performance_metrics USING btree (cold);

--
-- Name: ix_perf_metrics_deployment_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metrics_deployment_id ON public.performance_metrics USING btree (deployment_id);

--
-- Name: ix_perf_metrics_metric_type; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metrics_metric_type ON public.performance_metrics USING btree (metric_type);

--
-- Name: ix_queue_exclusion_groups_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_queue_exclusion_groups_user_id ON public.queue_exclusion_groups USING btree (user_id);

--
-- Name: ix_reading_plan_dependencies_dependency_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_dependencies_dependency_id ON public.reading_plan_dependencies USING btree (dependency_id);

--
-- Name: ix_reading_plan_issues_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_issues_issue_id ON public.reading_plan_issues USING btree (issue_id);

--
-- Name: ix_reading_plan_issues_plan_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_issues_plan_issue ON public.reading_plan_issues USING btree (plan_id, issue_id);

--
-- Name: ix_reading_plan_source_placements_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_source_placements_plan_id ON public.reading_plan_source_placements USING btree (plan_id);

--
-- Name: ix_reading_plan_source_placements_source_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_source_placements_source_id ON public.reading_plan_source_placements USING btree (plan_source_id);

--
-- Name: ix_reading_plan_sources_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_sources_plan_id ON public.reading_plan_sources USING btree (plan_id);

--
-- Name: ix_recommendation_contexts_created_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_recommendation_contexts_created_at ON public.recommendation_contexts USING btree (created_at);

--
-- Name: ix_recommendation_contexts_intent; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_recommendation_contexts_intent ON public.recommendation_contexts USING btree (intent);

--
-- Name: ix_release_published_order; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_published_order ON public.releases USING btree (status, visibility, released_at, sort_order, id);

--
-- Name: ix_release_sources_custom_cbl_list_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_custom_cbl_list_id ON public.reading_plan_release_sources USING btree (custom_cbl_list_id);

--
-- Name: ix_release_sources_enabled; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_enabled ON public.reading_plan_release_sources USING btree (enabled);

--
-- Name: ix_release_sources_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_plan_id ON public.reading_plan_release_sources USING btree (plan_id);

--
-- Name: ix_release_sources_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_thread_id ON public.reading_plan_release_sources USING btree (thread_id);

--
-- Name: ix_revoked_tokens_expires_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_revoked_tokens_expires_at ON public.revoked_tokens USING btree (expires_at);

--
-- Name: ix_revoked_tokens_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_revoked_tokens_user_id ON public.revoked_tokens USING btree (user_id);

--
-- Name: ix_session_ended_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_session_ended_at ON public.sessions USING btree (ended_at);

--
-- Name: ix_session_started_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_session_started_at ON public.sessions USING btree (started_at);

--
-- Name: ix_session_user_ended_started; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_session_user_ended_started ON public.sessions USING btree (user_id, ended_at, started_at);

--
-- Name: ix_snapshot_created_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_created_at ON public.snapshots USING btree (created_at);

--
-- Name: ix_snapshot_event_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_event_id ON public.snapshots USING btree (event_id);

--
-- Name: ix_snapshot_session_delta_lookup; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_session_delta_lookup ON public.snapshots USING btree (session_id, snapshot_kind, schema_version, created_at, id);

--
-- Name: ix_snapshot_session_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_session_id ON public.snapshots USING btree (session_id);

--
-- Name: ix_tag_assignments_tag_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tag_assignments_tag_id ON public.tag_assignments USING btree (tag_id);

--
-- Name: ix_tag_assignments_target; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tag_assignments_target ON public.tag_assignments USING btree (target_type, target_id);

--
-- Name: ix_tags_normalized_name; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tags_normalized_name ON public.tags USING btree (normalized_name);

--
-- Name: ix_tags_owner_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tags_owner_user_id ON public.tags USING btree (owner_user_id);

--
-- Name: ix_tags_scope; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tags_scope ON public.tags USING btree (scope);

--
-- Name: ix_taste_signal_user_verdict; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_taste_signal_user_verdict ON public.taste_signals USING btree (user_id, user_verdict);

--
-- Name: ix_thread_catalog_series; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_catalog_series ON public.threads USING btree (catalog_series_id);

--
-- Name: ix_thread_external_series_external_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_external_series_external_id ON public.thread_external_series_mappings USING btree (external_identity_id);

--
-- Name: ix_thread_external_series_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_external_series_thread_id ON public.thread_external_series_mappings USING btree (thread_id);

--
-- Name: ix_thread_last_activity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_last_activity ON public.threads USING btree (last_activity_at);

--
-- Name: ix_thread_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_position ON public.threads USING btree (queue_position);

--
-- Name: ix_thread_status; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_status ON public.threads USING btree (status);

--
-- Name: ix_thread_user_active_queue_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_active_queue_position ON public.threads USING btree (user_id, is_blocked, queue_position, id) WHERE ((status)::text = 'active'::text);

--
-- Name: ix_thread_user_completed_created_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_completed_created_id ON public.threads USING btree (user_id, created_at, id) WHERE ((status)::text = 'completed'::text);

--
-- Name: ix_thread_user_completed_title_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_completed_title_id ON public.threads USING btree (user_id, title, id) WHERE ((status)::text = 'completed'::text);

--
-- Name: ix_thread_user_status_blocked_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_status_blocked_position ON public.threads USING btree (user_id, status, is_blocked, queue_position);

--
-- Name: ix_thread_user_status_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_status_position ON public.threads USING btree (user_id, status, queue_position);

--
-- Name: ix_threads_queue_exclusion_group_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_threads_queue_exclusion_group_id ON public.threads USING btree (queue_exclusion_group_id);

--
-- Name: uq_cbl_replacement_idempotency; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_cbl_replacement_idempotency ON public.custom_cbl_replacement_snapshots USING btree (user_id, list_id, idempotency_key) WHERE (idempotency_key IS NOT NULL);

--
-- Name: uq_cbl_replacement_undo_idempotency; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_cbl_replacement_undo_idempotency ON public.custom_cbl_replacement_snapshots USING btree (user_id, list_id, undo_idempotency_key) WHERE (undo_idempotency_key IS NOT NULL);

--
-- Name: uq_collection_exclusion_owner_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_collection_exclusion_owner_issue ON public.collection_exclusions USING btree (user_id, issue_id) WHERE (issue_id IS NOT NULL);

--
-- Name: uq_collection_exclusion_owner_thread; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_collection_exclusion_owner_thread ON public.collection_exclusions USING btree (user_id, thread_id) WHERE (thread_id IS NOT NULL);

--
-- Name: uq_collection_exclusion_owner_volume; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_collection_exclusion_owner_volume ON public.collection_exclusions USING btree (user_id, provider, external_volume_id) WHERE (external_volume_id IS NOT NULL);

--
-- Name: uq_tag_assignments_target; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_tag_assignments_target ON public.tag_assignments USING btree (tag_id, target_type, target_id);

--
-- Name: uq_tags_global_names; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_tags_global_names ON public.tags USING btree (normalized_name) WHERE ((scope)::text = 'global'::text);

--
-- Name: uq_tags_private_names; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_tags_private_names ON public.tags USING btree (owner_user_id, normalized_name) WHERE ((scope)::text = 'private'::text);

--
--

--
-- Name: public; Type: SCHEMA; Schema: -; Owner: -
--

CREATE SCHEMA public;

--
-- Name: catalog_commit_receipts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.catalog_commit_receipts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: catalog_issues_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.catalog_issues_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: catalog_series_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.catalog_series_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_adoption_receipts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_adoption_receipts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_source_entries_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_source_entries_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_source_lists_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_source_lists_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_sources_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_sources_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: collection_exclusions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.collection_exclusions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_canonical_aliases_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_canonical_aliases_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_global_corrections_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_global_corrections_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_global_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_global_mappings_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_mapping_conflicts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_mapping_conflicts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: continuity_plans_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.continuity_plans_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: continuity_rule_selected_members_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.continuity_rule_selected_members_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: continuity_rules_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.continuity_rules_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_entries_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_entries_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_lists_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_lists_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_overlap_decisions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_overlap_decisions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_replacement_snapshots_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_replacement_snapshots_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_source_links_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_source_links_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: delivery_records_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.delivery_records_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: dependencies_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.dependencies_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: dependency_group_memberships_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.dependency_group_memberships_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: dependency_groups_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.dependency_groups_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.events_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: external_identities_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.external_identities_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: failed_login_attempts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.failed_login_attempts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_duplicate_reconciliations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_duplicate_reconciliations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_external_identity_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_external_identity_mappings_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_metadata_corrections_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_metadata_corrections_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_read_operation_items_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_read_operation_items_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_read_operations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_read_operations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issues_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--
