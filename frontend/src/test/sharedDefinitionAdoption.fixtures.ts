/**
 * Shared Reading List definition adoption flows (#7356). The global definition
 * spec and the discovery spec both drive the same preview-adopt path, so the
 * flow lives here once instead of being copied per spec.
 */
import { expect, type Page } from '@playwright/test'
import { isNumber, isObject } from '../utils/runtimeChecks'
import { authHeaders } from './helpers'

/** Adopt a shared definition from its Discover card through the preview confirm. */
export async function adoptDefinition(page: Page, name: string): Promise<number> {
  await page.goto('/reading-lists')
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  await page.getByRole('button', { name: 'Browse shared orders' }).click()
  const card = page.getByRole('article', { name })
  await card.getByRole('button', { name: 'Preview' }).click()
  const preview = page.getByRole('dialog', { name })
  await preview.getByRole('button', { name: 'Add to my reading lists' }).click()
  const confirm = page.getByRole('dialog', { name: 'Add to my reading lists?' })
  await confirm.getByRole('button', { name: 'Add to my reading lists' }).click()
  await expect(preview).toContainText('Added to Following')
  await preview.getByRole('link', { name: 'Open my list' }).click()
  await expect(page.getByRole('list', { name: 'Shared order' })).toBeVisible()
  const listId = Number(page.url().split('/').pop())
  expect(Number.isSafeInteger(listId) && listId > 0).toBe(true)
  return listId
}

/**
 * The author's own definition offers no Adopt action, so adopt it over HTTP and
 * reopen the followed card to reach the shared order.
 */
export async function openAuthorDefinition(page: Page, definitionId: number, name: string): Promise<number> {
  await page.goto('/reading-lists')
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  await page.getByRole('button', { name: 'Browse shared orders' }).click()
  await page.getByRole('checkbox', { name: 'Include my lists' }).click()
  const card = page.getByRole('article', { name })
  await expect(card).toContainText('Created by you')
  await expect(card.getByRole('button', { name: /Adopt|Remove/ })).toHaveCount(0)
  await expect(card.getByRole('link', { name: 'Open my list' })).toHaveCount(0)
  const response = await page.request.post(`/api/v2/globalCblDefinitions/${definitionId}/adoptions`, { headers: await authHeaders(page) })
  expect(response.ok(), await response.text()).toBe(true)
  // The adopt response is decoded as JSON and narrowed with runtime checks: the
  // list id is read only after it proves to be a positive safe integer, so no
  // type assertion is needed on untrusted response bytes.
  const body: unknown = await response.json()
  const rawListId = isObject(body) ? body.custom_cbl_list_id : null
  const listId = isNumber(rawListId) ? rawListId : Number.NaN
  expect(Number.isSafeInteger(listId) && listId > 0).toBe(true)
  await page.reload()
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  await page.getByRole('button', { name: 'Browse shared orders' }).click()
  await page.getByRole('checkbox', { name: 'Include my lists' }).click()
  const followed = page.getByRole('article', { name })
  await expect(followed).toContainText('Following')
  await followed.getByRole('link', { name: 'Open my list' }).click()
  await expect(page.getByRole('list', { name: 'Shared order' })).toBeVisible()
  return listId
}
