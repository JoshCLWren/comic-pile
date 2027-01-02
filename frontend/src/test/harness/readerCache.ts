import type { Page } from '@playwright/test'
import { READER_CACHE_STORAGE_KEY } from '../../services/readerCacheStorage'

/**
 * Make every later load of this page start with no stored reader cache (#8406).
 *
 * A reload shows the stored data and refetches an entry only once it is stale.
 * A test that changes data behind the app's back, or that needs a first load to
 * fail, must start the next load like a device that has stored nothing.
 */
export async function loadWithoutStoredReaderCache(page: Page): Promise<void> {
  await page.addInitScript((key) => localStorage.removeItem(key), READER_CACHE_STORAGE_KEY)
}
