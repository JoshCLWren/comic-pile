-- Deterministic migration fixture: user 2's equivalent source adoption is
-- inserted first so authority selection cannot accidentally rely on row order.
INSERT INTO public.users (id, username, email, password_hash, created_at)
VALUES
  (628902, 'fixture-user-2', 'fixture-2@example.com', 'hash', NOW()),
  (1, 'fixture-owner', 'fixture-1@example.com', 'hash', NOW()),
  (628903, 'fixture-user-3', 'fixture-3@example.com', 'hash', NOW());

INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
VALUES
  (628920, 1, 'Fixture owner comics', 'Comic', 0, 1, 'active', NOW(), 4),
  (628921, 628902, 'Fixture reader comics', 'Comic', 0, 1, 'active', NOW(), 4),
  (628922, 628903, 'Fixture customized comics', 'Comic', 0, 1, 'active', NOW(), 4);

INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
VALUES
  (628930, 628920, '1', 1, 'unread', NULL, NOW()),
  (628931, 628920, '1 Annual', 2, 'unread', NULL, NOW()),
  (628932, 628920, '1 Variant A', 3, 'unread', NULL, NOW()),
  (628933, 628920, 'Unmapped', 4, 'unread', NULL, NOW()),
  (628940, 628921, '1', 1, 'unread', NULL, NOW()),
  (628941, 628921, '1 Annual', 2, 'unread', NULL, NOW()),
  (628942, 628921, '1 Variant A', 3, 'unread', NULL, NOW()),
  (628943, 628921, 'Unmapped', 4, 'unread', NULL, NOW()),
  (628950, 628922, '1', 1, 'unread', NULL, NOW()),
  (628951, 628922, '1 Annual', 2, 'unread', NULL, NOW()),
  (628952, 628922, '1 Variant A', 3, 'unread', NULL, NOW()),
  (628953, 628922, 'Unmapped', 4, 'unread', NULL, NOW());

INSERT INTO public.external_identities
  (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
VALUES
  (628960, 'comicvine', 'issue', 'fixture-issue-1', '{}'::json, NOW(), NOW()),
  (628961, 'comicvine', 'issue', 'fixture-annual-1', '{}'::json, NOW(), NOW()),
  (628962, 'comicvine', 'issue', 'fixture-variant-a', '{}'::json, NOW(), NOW()),
  (628963, 'comicvine', 'series', 'fixture-series', '{}'::json, NOW(), NOW());

INSERT INTO public.issue_external_identity_mappings
  (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
VALUES
  (628970, 628930, 628960, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628971, 628931, 628961, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628972, 628932, 628962, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628973, 628940, 628960, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628974, 628941, 628961, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628975, 628942, 628962, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628976, 628950, 628960, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628977, 628951, 628961, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json),
  (628978, 628952, 628962, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json);

INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
VALUES (628980, 'fixture/global-cbl', 'fixture-source-revision-2', NOW(), NOW(), NOW());
INSERT INTO public.cbl_source_lists
  (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
VALUES (628981, 628980, 'Fixture/Annual-and-Variant.cbl', 'Annual and Variant', 4,
        'source-content-hash-2', 'fixture-source-revision-2', TRUE, NOW(), NOW());
INSERT INTO public.cbl_source_entries
  (id, list_id, "position", series_name, issue_number, volume_year, publication_year,
   external_issue_identity_id, external_series_identity_id, created_at)
VALUES
  (628990, 628981, 1, 'Fixture Series', '1', 2020, 2020, 628960, 628963, NOW()),
  (628991, 628981, 2, 'Fixture Annual', '1 Annual', 2020, 2020, 628961, 628963, NOW()),
  (628992, 628981, 3, 'Fixture Series', '1 Variant A', 2020, 2020, 628962, 628963, NOW()),
  (628993, 628981, 4, 'Unmapped Series', 'Unmapped', 2020, 2020, NULL, 628963, NOW());

-- Insert user 2 before user 1. Both have equivalent authored source copies.
INSERT INTO public.custom_cbl_lists (id, user_id, name, description, created_at, updated_at, mode)
VALUES
  (629002, 628902, 'Annual and Variant', 'source adaptation', NOW(), NOW(), 'loose'),
  (629001, 1, 'Annual and Variant', 'source adaptation', NOW(), NOW(), 'loose'),
  (629003, 628903, 'Annual and Variant', 'intentionally customized', NOW(), NOW(), 'strict'),
  (629004, 628902, 'Shared Name', 'first authored definition', NOW(), NOW(), 'loose'),
  (629005, 628903, 'Shared Name', 'different authored definition', NOW(), NOW(), 'strict');

-- A durable adoption receipt must survive the shared-definition backfill and
-- retry; the migration layer never rewrites user-authored receipts.
INSERT INTO public.continuity_plans
  (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
VALUES (629010, 1, 'Fixture receipt plan', 'informational', '[]'::json, '[]'::json, NOW(), NOW());
INSERT INTO public.cbl_adoption_receipts
  (id, user_id, cbl_source_list_id, plan_id, request_fingerprint, created_at, response_json)
VALUES (629020, 1, 628981, 629010, 'fixture-request-fingerprint', NOW(),
        '{"plan_id": 629010, "source": "fixture"}'::jsonb);

INSERT INTO public.custom_cbl_source_links
  (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, source_content_hash, created_at, updated_at)
VALUES
  (629012, 628902, 628981, 629002, 'fixture-source-revision-1', 'source-content-hash-1', NOW(), NOW()),
  (629011, 1, 628981, 629001, 'fixture-source-revision-2', 'source-content-hash-2', NOW(), NOW()),
  (629013, 628903, 628981, 629003, 'fixture-source-revision-1', 'custom-content-hash', NOW(), NOW());

INSERT INTO public.custom_cbl_entries
  (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
VALUES
  -- User 2 sequence inserted before user 1; personal skip is not authored state.
  (629022, 629002, 628940, 1, NOW(), FALSE, '[]'::json, 'none', TRUE),
  (629023, 629002, 628941, 2, NOW(), TRUE, '[628940]'::json, 'after_previous', FALSE),
  (629024, 629002, 628942, 3, NOW(), FALSE, '[]'::json, 'hold', FALSE),
  (629025, 629002, 628943, 4, NOW(), FALSE, '[]'::json, 'none', FALSE),
  -- User 1 is authoritative, same identity-level sequence and rules.
  (629021, 629001, 628930, 1, NOW(), FALSE, '[]'::json, 'none', FALSE),
  (629026, 629001, 628931, 2, NOW(), TRUE, '[628930]'::json, 'after_previous', FALSE),
  (629027, 629001, 628932, 3, NOW(), FALSE, '[]'::json, 'hold', FALSE),
  (629028, 629001, 628933, 4, NOW(), FALSE, '[]'::json, 'none', FALSE),
  -- Same source identity, but a genuinely different adaptation: reversed order,
  -- different mode, checkpoint and gate. It must remain its own definition.
  (629031, 629003, 628952, 1, NOW(), FALSE, '[]'::json, 'none', FALSE),
  (629032, 629003, 628951, 2, NOW(), TRUE, '[628952]'::json, 'hold', FALSE),
  (629033, 629003, 628950, 3, NOW(), FALSE, '[]'::json, 'after_previous', FALSE),
  (629034, 629003, 628953, 4, NOW(), FALSE, '[]'::json, 'none', FALSE),
  -- Same display title does not mean same authored definition.
  (629041, 629004, 628940, 1, NOW(), FALSE, '[]'::json, 'none', FALSE),
  (629051, 629005, 628952, 1, NOW(), FALSE, '[]'::json, 'hold', FALSE);
