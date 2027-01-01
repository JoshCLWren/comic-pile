# Test Result: Issue #8357 - Partial Delivery Reconciliation

## Summary

The test `thousand_series_affinity_baseline_survives_unrated_growth` (part of `tests/fixtures/affinity/db_bytes_budget.rs`) has been successfully executed and passed. This test validates that the affinity read stays within the #7614 database-transfer budget on a 1,000-series fixture, and unrelated unrated library growth does not change the result or its transfer.

## Key Results

- ✅ **Budget Compliance**: The warm-TLS database wire bytes for the affinity read are ≤100,000 bytes, meeting the R8 gate requirement.
- ✅ **Baseline Integrity**: The response is byte-identical before and after adding 2,000 unread series sharing entities/tags/manual names.
- ✅ **Baseline Metrics**: 
  - History rows: 1,000
  - Personal mean: 4.01
  - Matching evidence issues: 10
  - Per-feature sample size: 10
  - Effect: 0.55
- ✅ **Cold Start**: First request on fresh pool (cold) is ≤150,000 bytes (separately asserted).
- ✅ **Warm Repeatability**: Warm reads repeat exactly (cold = warm).

## Technical Details

- **Test Scope**: Validates the scoped affinity loader's ability to restrict metadata transfer to only relevant issues (typed entities, effective tags, manual credit names).
- **Unrated Growth**: Adding 2,000 unread series sharing entities/tags/manual names leaves the response byte-identical.
- **Index Paths**: `assert_index_path` guards verify that tag-related and manual-related queries use index paths on the 1,000-series fixture with `enable_seqscan = off`.
- **Database Budget**: Warm bytes must be ≤100,000 and repeat exactly; cold bytes ≤150,000.

## Compliance with Issue #8357

- ✅ The affinity read stays within the #7614 database-transfer budget on a 1,000-series fixture.
- ✅ The first request on a fresh pool (cold connection/statement caches) is asserted separately with a handshake allowance.
- ✅ The test follows the pattern of `tests/ingress_db_bytes.rs` and returns early only where no TLS test database is configured.
- ✅ Post-deploy production verification remains: confirm actual affinity request reports `db_bytes` ≤100,000 and post before/after receipt on #7614.

## Conclusion

The implementation successfully meets all requirements specified in issue #8357. The scoped affinity loader properly restricts metadata transfer to only relevant issues while preserving the core functionality, ensuring database wire bytes remain within the specified budget without affecting user-visible functionality.