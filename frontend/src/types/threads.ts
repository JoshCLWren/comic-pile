/**
 * Filtered reads on the canonical v2 thread collection (#5971).
 *
 * `collection` selects the documented collection and `filter` is its accepted
 * alias. `stale` additionally accepts `days`; `completed` and `excluded` reuse
 * the bounded page contract. `order_by` is the documented alias of `sort`.
 */
export interface ThreadQueryParams {
  search?: string;
  sort?: 'position' | 'title' | 'created';
  order_by?: 'position' | 'title' | 'created';
  collection?: 'active' | 'completed' | 'stale' | 'excluded';
  filter?: 'active' | 'completed' | 'stale' | 'excluded';
  days?: number;
  page_size?: number;
  page_token?: string;
}
