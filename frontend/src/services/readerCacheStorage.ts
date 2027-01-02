/**
 * Where the reader query cache (#8406) lives on this device. It has no imports
 * so the API client can wipe it the moment the stored token is dropped.
 */
export const READER_CACHE_STORAGE_KEY = 'comic-pile-reader-cache'

/** Forget every stored reader query. Missing or blocked storage is ignored. */
export function removeStoredReaderCache(): void {
  try {
    globalThis.localStorage?.removeItem(READER_CACHE_STORAGE_KEY)
  } catch {
    // Private mode or policy can block storage; there is nothing to forget then.
  }
}
