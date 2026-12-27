/* Issue and issue list types (#7424). */

import type { components } from '../generated/openapi'

/**
 * A single issue within a thread, derived from the generated `IssueResponse`.
 *
 * The server contract is the authority for every transport field; this alias
 * only applies the two presentation normalizations the UI depends on:
 *
 * - `status` is narrowed to the two states the reader UI can act on. The
 *   generated schema types it as a plain string, so a widened contract cannot
 *   silently introduce an unhandled status branch.
 * - `position` is optional because queue- and selector-shaped payloads omit the
 *   reading-order position even though the canonical list response includes it.
 *
 * Do not replace this with a standalone interface: the duplicate-authority
 * guard (`tests/test_frontend_server_contract_types.py`) fails when a
 * handwritten object shape reuses a generated schema name.
 */
export type Issue = Omit<components['schemas']['IssueDetailResponse'], 'status' | 'position' | 'on_sale_date'> & {
  /** Current reading status */
  status: 'unread' | 'read';
  /** Canonical one-based reading-order position when supplied by the API */
  position?: number;
  /** Alternate overall/story number for the same physical comic (#4652). */
  issue_number_alias?: string | null;
  /** Authored number with alias when distinct. */
  display_issue_number?: string;
  /**
   * Reader-entered on-sale day (`YYYY-MM-DD`) from the native issue read, or
   * `null` when unknown (#6656). Optional because queue-shaped payloads may omit
   * it while the generated IssueDetailResponse contract catches up.
   */
  on_sale_date?: string | null;
};

/**
 * Paginated issue list, derived from the generated `IssueListResponse`.
 *
 * `issues` is retyped to the narrowed {@link Issue} view model. `next_page_token`
 * is normalized back to a required `string | null` because the pagination
 * consumers read it unconditionally and the Python handler always serializes it
 * (the generated schema marks it optional only because it declares a default).
 */
export type IssueListResponse = Omit<
  components['schemas']['ThreadIssueListResponse'],
  'issues' | 'next_page_token'
> & {
  /** Array of issues for the current page */
  issues: Issue[];
  /** Token for fetching next page (null if no more pages) */
  next_page_token: string | null;
  /** Snapshot that reverses a committed create through the undo API (#4654). */
  undo_snapshot_id?: number | null;
};
