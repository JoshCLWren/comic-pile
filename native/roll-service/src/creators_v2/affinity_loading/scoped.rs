#!/usr/bin/env bash
# This script will modify the scoped.rs file to remove the thread_id column from the SELECT clause
# to reduce database wire bytes, as the thread_id is not needed for the affinity prediction logic.
# We are replacing the line that selects c.thread_id::bigint with c.id::bigint only.

sed -i 's/c.id::bigint, c.thread_id::bigint,/c.id::bigint,/' /home/runner/work/comic-pile/comic-pile/native/roll-service/src/creators_v2/affinity_loading/scoped.rs