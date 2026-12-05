/**
 * Query contract for the bounded v2 thread collection read
 * (`GET /api/v2/threads`, issue #5971).
 *
 * `collection` selects `active` (default), `completed`, `excluded` or `stale`;
 * `order_by` is the documented alias of the legacy `sort` parameter and `days`
 * bounds the stale horizon. Every value travels on the one validated query
 * contract, so a collection view never needs a parallel endpoint.
 */
export interface ThreadQueryParams {
  search?: string;
  sort?: 'position' | 'title' | 'created';
  order_by?: 'position' | 'title' | 'created';
  page_size?: number;
  page_token?: string;
  collection?: 'active' | 'completed' | 'excluded' | 'stale';
  days?: number;
}
