import { expect, type Page } from '@playwright/test'

/**
 * Open the compact Roll candidate picker (#6045).
 *
 * The retired inline cover board used to expose `Die face N` buttons directly
 * in the pool. They now live inside the `Comics in this roll` dialog, so tests must
 * open it before locating a face. Idempotent: callers may invoke it even when a
 * previous step already left the dialog open.
 */
export async function openRollCandidates(page: Page): Promise<void> {
  const dialog = page.getByTestId('roll-candidates-dialog')
  if (await dialog.isVisible().catch(() => false)) return

  const trigger = page.getByTestId('roll-candidates-trigger')
  await expect(trigger).toBeVisible()
  await trigger.click()
  await expect(dialog).toBeVisible()
}
