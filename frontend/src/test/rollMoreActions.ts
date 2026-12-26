/**
 * Issue #6939: Reset Dice, Pick manually and Shuffle My Comics live in one
 * More Roll actions menu at every width, so specs open the menu first.
 */
import { expect, type Locator, type Page } from '@playwright/test'

export type RollMoreAction = 'Reset Dice' | 'Pick manually' | 'Shuffle My Comics'

export function rollMoreActionsTrigger(page: Page): Locator {
  return page.getByRole('button', { name: 'More Roll actions', exact: true })
}

export async function chooseRollMoreAction(page: Page, action: RollMoreAction): Promise<void> {
  await rollMoreActionsTrigger(page).click()
  const item = page.getByRole('menuitem', { name: action, exact: true })
  await expect(item).toBeVisible()
  await item.click()
}
