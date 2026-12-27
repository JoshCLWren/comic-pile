import { type Page, type Locator, expect } from '@playwright/test';
import { SELECTORS } from './selectors';

export async function waitForQueueReady(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { name: 'My Comics', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Add Series' }).first()).toBeVisible()
}

/** Exact Queue title locator. Substring `getByText('Test Thread 1')` also hits 10–19. */
export function queueThreadTitle(page: Page, title: string): Locator {
  return page.getByText(title, { exact: true })
}

export async function gotoQueue(page: Page): Promise<void> {
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
}

/**
 * Opens the typed Add Series form from the Queue.
 *
 * "Add series" opens the ComicVine search first; the typed form is the
 * in-dialog fallback behind "Can't find it? Type it in" (#7837).
 */
export async function openTypedAddSeriesForm(page: Page): Promise<void> {
  await page.getByRole('button', { name: /add series/i }).first().click()
  await page.getByTestId('add-series-type-in').click()
}

export async function waitForThreadInQueue(page: Page, title: string): Promise<void> {
  await expect(
    page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title }),
  ).toBeVisible()
}
