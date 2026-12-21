/* releases query keys (#6897): kept beside queryKeys.ts so releases changes edit only this file. */

export const releasesKeys = {
  all: ['releases'] as const,
  pages: () => ['releases', 'pages'] as const,
  /**
   * Canonical infinite Releases list key. The opaque continuation cursor is
   * intentionally excluded so the key stays stable across keyset pages; the
   * cursor lives in `pageParam`, not the key. Changing `pageSize` becomes a
   * distinct query that resets to the first page.
   */
  list: ({ pageSize }: { pageSize: number }) =>
    ['releases', 'pages', { pageSize }] as const,
}