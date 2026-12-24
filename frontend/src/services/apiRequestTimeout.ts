/**
 * Browser budget for an ordinary API request, in milliseconds.
 *
 * The Rust service stops a request at its own deadline
 * (`DEFAULT_REQUEST_TIMEOUT_MS` in `native/roll-service/src/config.rs`) and
 * answers with a structured 503. The browser waits a margin longer, so that
 * answer reaches the reader instead of a bare client timeout (#7944).
 * Per-route budgets keep the same order: the server deadline stays below the
 * browser timeout (for example `COMICVINE_RELATED_TIMEOUT_MS`).
 */
export const SERVER_REQUEST_DEADLINE_MS = 10_000
export const SERVER_ANSWER_MARGIN_MS = 2_000
export const API_REQUEST_TIMEOUT_MS = SERVER_REQUEST_DEADLINE_MS + SERVER_ANSWER_MARGIN_MS
