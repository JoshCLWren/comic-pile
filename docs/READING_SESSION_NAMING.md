# Reading Session Naming Convention

## Rule

The durable reading-history model is the Rust `ReadingSession` resource, backed by the `sessions` table. In application code, never shorten it to ambiguous `Session`, `sessions`, or `SessionModel` when authentication state could be confused with reading history.

Auth state uses precise names: access token, refresh token, `password_changed_at` credential epoch, `revoked_tokens`, and `password_reset_tokens`. There is no auth-session persistence model. A password reset must preserve populated reading history.

## Current native implementation

| Concept | Current symbol/path | Notes |
| --- | --- | --- |
| Durable reading history | `ReadingSession` in `native/roll-service/src/reading_session.rs` | Owner-scoped durable history |
| Reading-session SQL/persistence | `native/roll-service/src/reading_session.rs`, `undo_apply.rs` | Qualified by the reading-history domain |
| Auth identity | `native/roll-service/src/auth/` | Access/refresh credentials and credential epoch only |
| Password reset | `native/roll-service/src/auth/services.rs` | Reset-token and user credential state; must not read/write reading history |
| Public wire table name | `sessions` | Storage compatibility name; not a code-level domain noun |

The auth module must not import or call reading-history persistence. Revoke credentials through auth state; reading history is not a credential.

## Current HTTP resources

- No read-only session resource remains. #5886 retired `GET /api/v2/readingSessions`, `/{session_id}`, `/details`, `/snapshots` and `GET /api/v2/undo/{session_id}/snapshots` with no renamed compatibility alias; each returns the Rust JSON 404. Chronological history is `GET /api/v2/activity`.
- Exact issue-create/Edit Series correction is the sessionless `POST /api/v2/undo/snapshots/{snapshot_id}/restore` (#3230), keyed by the snapshot's event/operation identity. The legacy session-keyed `POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore` is deleted (#3230) and returns the Rust JSON 404 at the ingress; the `snapshots.session_id` linkage column is dropped with it.

The v1 session list/get operations and their unversioned aliases are retired. `POST /api/v2/readingSessions` (session initialization) and `GET /api/v2/roll/bootstrap` are also retired (#4299): neither is registered and both return the Rust JSON 404. The Roll page instead reads die-state, eligible-issue-ids and issue cards, and a Roll write that needs a reading session initializes one itself server-side (`reading_session_write::resolve_or_initialize`, #6497), so no client calls a session-initialization endpoint. See [RUST_ROLL_BOOTSTRAP_CONTRACT.md](RUST_ROLL_BOOTSTRAP_CONTRACT.md).

**Compatibility note:** [#4405](https://github.com/JoshCLWren/comic-pile/issues/4405) establishes sessionless Roll with browser-owned pending state. Pending selection is browser-owned (#4350) and no client-facing bootstrap or session-initialization route remains (#4299); durable `ReadingSession` history is still server-side. The qualified `ReadingSession` name remains necessary for durable history.

Storage/API edges keep the established wire names listed above: the `sessions` table remains durable history storage. The canonical correction route has no session segment. Retired v1-era names such as `/api/session/`, `SessionListItem`, or singular `SessionDetail` are not current contracts. Ambiguity is resolved in code, not by renaming an established wire contract.

## Historical incident and rationale

The #2996 password-reset incident came from conflating authentication state with reading history. The corrective rule is architectural: auth code operates only on auth state, while reading-history code uses the qualified `ReadingSession` name. The former Python model/repository/service paths and Python naming-guard tests are historical and no longer exist.

## Verification boundary

Current Rust modules and DB-backed HTTP tests are the implementation witnesses. A dedicated native regression proving that password reset preserves a populated reading-history library is not claimed by this document; that remains a focused auth-test gap to record and repair in the owning work rather than assuming the old Python test still runs.
