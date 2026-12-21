# Reading Session Naming Convention

## Rule

Durable reading history is owner-scoped `events`, surfaced by `GET /api/v2/activity`. There is no reading-session object, table, route, or cache namespace; #5886 removed the remaining storage and dead code.

Auth state uses precise names: access token, refresh token, `password_changed_at` credential epoch, `revoked_tokens`, and `password_reset_tokens`. There is no auth-session persistence model. A password reset must preserve populated reading history.

## Current native implementation

| Concept | Current symbol/path | Notes |
| --- | --- | --- |
| Durable reading history | `events` rows, projected by `activity.rs` | Owner-scoped durable history |
| Reading-history corrections | `undo_apply.rs` event/operation-keyed snapshots | No session linkage |
| Auth identity | `native/roll-service/src/auth/` | Access/refresh credentials and credential epoch only |
| Password reset | `native/roll-service/src/auth/services.rs` | Reset-token and user credential state; must not read/write reading history |
| Roll pending state | `reading_session_write.rs` event-derived helpers | Pending selection and reading mode are event-sourced; the module name predates #5886 but owns no session storage |

The auth module must not import or call reading-history persistence. Revoke credentials through auth state; reading history is not a credential.

## Current HTTP resources

- No session resource remains. #5886 retired `GET /api/v2/readingSessions`, `/{session_id}`, `/details`, `/snapshots` and `GET /api/v2/undo/{session_id}/snapshots` with no renamed compatibility alias; each returns the Rust JSON 404. Chronological history is `GET /api/v2/activity`.
- Exact issue-create/Edit Series correction is `POST /api/v2/undo/snapshots/{snapshot_id}/restore` (#3230), keyed by the snapshot's event/operation identity. The legacy session-keyed `POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore` is deleted (#3230) and returns the Rust JSON 404 at the ingress.
- `POST /api/v2/readingSessions` (session initialization) and `GET /api/v2/roll/bootstrap` are retired (#4299). The Roll page reads `GET /api/v2/roll/die-state`, `GET /api/v2/roll/eligible-issue-ids` and `POST /api/v2/issues/cards`; Roll pending state and reading mode are event-derived, with no client session-initialization call. See [RUST_ROLL_BOOTSTRAP_CONTRACT.md](RUST_ROLL_BOOTSTRAP_CONTRACT.md).

## Historical incident and rationale

The #2996 password-reset incident came from conflating authentication state with reading history. The corrective rule is architectural: auth code operates only on auth state, while reading-history code operates on durable owner-scoped events and operations.
