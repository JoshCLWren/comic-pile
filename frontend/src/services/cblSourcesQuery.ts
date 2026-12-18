/**
 * Canonical v2 CBL catalog query helpers (#5712).
 *
 * The browser keeps a deep-linkable numeric page position while the API uses
 * an opaque, replay-checked `page_token`; these helpers translate between the
 * two without ever emitting a non-canonical `page=` parameter.
 */

/** Canonical AIP-122 collection segments for the shared CBL catalog. */
export const CBL_SOURCES_PATH = '/api/v2/cblSources'
export const CBL_OCCURRENCES_PATH = '/api/v2/cblOccurrences'

/**
 * Build the opaque continuation cursor for a requested one-based page. The
 * server issues the same shape in `next_page_token` and rejects a token whose
 * filter/ordering/page size no longer matches the request.
 */
export function encodeSourcePageToken(
  page: number,
  filter: string,
  orderBy: string,
  pageSize: number,
): string {
  const payload = JSON.stringify({ p: page, f: filter, o: orderBy, s: pageSize })
  // `btoa` consumes Latin-1 bytes while the Rust cursor is UTF-8 JSON. Encode
  // the payload to UTF-8 first so non-ASCII filters survive the round trip.
  const bytes = new TextEncoder().encode(payload)
  let binary = ''
  for (const byte of bytes) binary += String.fromCharCode(byte)
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

/** Named query contract for the canonical catalog List request. */
export interface SourceBrowseParams {
  filter: string
  order_by: string
  page_size: string
  page_token?: string
}

/** Fold the browser's folder/search position into one canonical `filter`. */
export function sourceFilter(options: { folder?: string; query?: string }): string {
  const query = options.query?.trim()
  if (query) return `q:${query}`
  const folder = options.folder?.trim()
  // The root folder must be spelled `folder:` rather than an empty string: the
  // server parses both as `SourceFilter::Folder("")`, whose canonical form is
  // `folder:`, and a page token whose `f` is empty is rejected with HTTP 400.
  return folder ? `folder:${folder}` : 'folder:'
}
