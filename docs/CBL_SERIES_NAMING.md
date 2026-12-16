# Names for newly materialized CBL series

A series title does not describe how the comic was acquired. New series created during Reading List adoption use the source series name and, when known, the volume year: `Green Lantern: Rebirth (2004)`. They never gain a `CBL:` prefix. Existing source links and identity evidence keep provenance without exposing it as part of the title.

The reader's ordinary titles are reserved. On a same-reader title collision, a readable `(run 2)`, `(run 3)`, etc. suffix distinguishes the new series. Names are reserved across the reader's collection, never by another reader's titles. An unknown year is omitted; long names are shortened without losing the year or run suffix. Collision checks run in the same transaction under the reader queue lock.

Confirmed volume identity takes precedence over titles, so the reader's existing series and custom title are reused. Title-key compatibility for missing series identities does not confirm a provider volume or overwrite a reader title. Historical prefixed titles remain readable to existing identity and mapping logic; no historical data is rewritten by adoption.

The preparation and naming logic lives in `native/roll-service/src/issue_identity/batch/targets.rs`. Database regressions cover name allocation, identity reuse, order, receipt replay and rollback.
