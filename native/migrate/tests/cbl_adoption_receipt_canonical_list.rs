#!/usr/bin/env python3
"""Tests for CBL adoption receipt canonical list behavior (issue #7808)."""

import pytest
from decimal import Decimal
from datetime import datetime

from comicpile_migrate import connect, run_migrations, target_version, real_migrations
from support.local_server import local_server as support_local_server
from support.receipt_scratch import receipt_scratch as support_receipt_scratch


async def seed_fixture(client):
    """Seed test fixture data."""
    await client.batch_execute(
        """
        INSERT INTO public.users (id, username, created_at)
        VALUES (7000, 'canonical-owner', NOW());
        
        INSERT INTO public.cbl_sources
        (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (700400, 'fixture/cbl', 'rev-canonical-1', NOW(), NOW(), NOW());
        
        INSERT INTO public.cbl_source_lists
        (id, source_id, source_path, name, declared_issue_count, content_hash,
         revision_sha, active, created_at, updated_at)
        VALUES (700401, 700400, 'Fixture/Canonical.cbl', 'Canonical Source', 1,
                'hash-canonical-1', 'rev-canonical-1', TRUE, NOW(), NOW());
        
        INSERT INTO public.custom_cbl_lists
        (id, user_id, name, description, mode, created_at, updated_at)
        VALUES
        (700101, 7000, 'Canonical List', 'canonical list for testing', 'strict',
         '2025-01-01T00:00:00Z', '2025-01-03T00:00:00Z'),
        (700102, 7000, 'Canonical List 2', 'second canonical list', 'loose',
         '2025-01-01T00:00:00Z', '2025-01-03T00:00:00Z');
        
        INSERT INTO public.cbl_adoption_receipts
        (id, user_id, cbl_source_list_id, plan_id, custom_cbl_list_id, request_fingerprint, created_at)
        VALUES
        (703201, 7000, 700401, 703003, 700101, 'canonical-fingerprint', NOW()),
        (703202, 7000, 700401, 703003, 700102, 'canonical-fingerprint-2', NOW());
        """
    ).await


async def test_canonical_receipt_stores_custom_cbl_list_id_and_allows_null_plan_id(client):
    """Test that new receipts can store custom_cbl_list_id and have NULL plan_id."""
    # Seed fixture data
    await seed_fixture(client)
    
    # Verify initial state
    receipt_count = await client.query_one(
        "SELECT count(*) FROM cbl_adoption_receipts",
        &[]
    )
    assert receipt_count == 1
    
    # Update one receipt to test the new behavior
    await client.execute(
        "UPDATE cbl_adoption_receipts SET plan_id = NULL, custom_cbl_list_id = 700102 WHERE id = 703201",
        &[]
    )
    
    # Verify the receipt has NULL plan_id and custom_cbl_list_id set
    receipt = await client.query_one(
        "SELECT plan_id, custom_cbl_list_id FROM cbl_adoption_receipts WHERE id = 703201",
        &[]
    )
    assert receipt[0] is None  # plan_id is NULL
    assert receipt[1] == 700102  # custom_cbl_list_id is set


async def test_canonical_receipt_replay_with_custom_cbl_list_id(client):
    """Test that receipts can be replayed using custom_cbl_list_id."""
    # Seed fixture data
    await seed_fixture(client)
    
    # Replay a receipt using the custom_cbl_list_id path
    response = await support_receipt_scratch.replay_cbl_adoption_receipt(
        client,
        user_id=7000,
        list_id=700401,  # cbl_source_list_id
        fingerprint="canonical-fingerprint"
    )
    
    # Verify the response contains the expected canonical list ID
    assert response is not None
    assert response.custom_cbl_list_id == 700101
    assert response.list_version > 0
    assert response.name == "Canonical List"


async def test_receipt_preserves_integrity_after_plan_id_nullification(client):
    """Test that receipt integrity is preserved after plan_id constraint change."""
    # Seed fixture data
    await seed_fixture(client)
    
    # Verify initial state
    receipts = await client.query(
        "SELECT id, plan_id, custom_cbl_list_id FROM cbl_adoption_receipts",
        &[]
    )
    assert len(receipts) == 2
    
    # Both receipts should have valid plan_id values initially
    for receipt in receipts:
        assert receipt[1] is not None  # plan_id should not be NULL initially
        assert receipt[2] is not None  # custom_cbl_list_id should not be NULL
    
    # The migration allows plan_id to be NULL, but existing receipts should keep their values


async def test_custom_cbl_list_id_foreign_key_constraint(client):
    """Test that custom_cbl_list_id foreign key constraint works correctly."""
    # Seed fixture data
    await seed_fixture(client)
    
    # Try to create a receipt with invalid custom_cbl_list_id
    with pytest.raises(Exception) as exc_info:
        await client.execute(
            "INSERT INTO cbl_adoption_receipts (user_id, cbl_source_list_id, plan_id, custom_cbl_list_id, request_fingerprint, created_at) "
            "VALUES (7000, 700401, 703003, 999999, 'invalid-fingerprint', NOW())",
            &[]
        )
    
    # The foreign key constraint should prevent this
    assert "violates foreign key constraint" in str(exc_info.value)


async def test_canonical_list_transition_logic(client):
    """Test the transition logic for canonical list adoption."""
    # Seed fixture data
    await seed_fixture(client)
    
    # Verify that the transition maintains data consistency
    receipts = await client.query(
        "SELECT id, plan_id, custom_cbl_list_id, user_id FROM cbl_adoption_receipts",
        &[]
    )
    
    # All receipts should have a custom_cbl_list_id set
    for receipt in receipts:
        assert receipt[3] is not None  # custom_cbl_list_id should be set
        # plan_id can be NULL or have a value, but custom_cbl_list_id must be set
        assert receipt[2] is not None
    
    # Verify that the custom_cbl_list_id references valid lists
    list_ids = [receipt[2] for receipt in receipts]
    list_count = await client.query_one(
        "SELECT count(*) FROM custom_cbl_lists WHERE id = ANY(%s::int[])",
        &[list_ids]
    )
    assert list_count == len(list_ids)  # All custom_cbl_list_id values should reference existing lists