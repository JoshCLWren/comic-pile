import { type Page, type Locator, expect } from '@playwright/test';
import { SELECTORS } from './selectors';

export async function waitForQueueReady(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { name: 'Queue', exact: true })).toBeVisible()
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

export async function waitForThreadInQueue(page: Page, title: string): Promise<void> {
  await expect(
    page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title }),
  ).toBeVisible()
}
