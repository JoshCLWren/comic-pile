# CBL Adoption Receipt Canonical List Tests

Tests for #7808 closure-critical acceptance contract:

- New receipts can have plan_id NULL and custom_cbl_list_id set
- Old receipts retain plan_id provenance until storage retirement
- The custom_cbl_list_id foreign key constraint works correctly

Each test creates and drops its own scratch database on the local disposable server named by `MIGRATE_TEST_DATABASE_URL`.