/**
 * ROLL-TAG-FILTERS (#6512 under #5962): saved Roll tag filters constrain the
 * real Roll pool. An exclude filter removes the tagged series from the die
 * faces and from the roll, one save hydrates die-state and eligible issue
 * ids without follow-up GETs, and Clear restores the full pool. No route mocks:
 * tagFilters, eligibility and the offer all run on the native service.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import {
  authHeaders,
  createThread,
  gotoRollPage,
  rollPoolThreadByTitle,
  startRequestLedger,
  waitForRollPageReady,
} from './helpers'
import { openRollCandidates } from './rollCandidates'

type CreatedTag = { tag: { id: number } }

async function createTaggedThread(page: Page, title: string, tagId: number): Promise<void> {
  const thread = await createThread(page, { title, issues_remaining: 2, total_issues: 2 })
  const response = await page.request.post(`/api/v2/tags/${tagId}/assignments`, {
    headers: await authHeaders(page),
    data: { target_type: 'Thread', target_id: thread.id },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
}

async function createTag(page: Page, name: string): Promise<number> {
  const response = await page.request.post('/api/v2/tags', {
    headers: await authHeaders(page),
    data: { name, color: 'red', scope: 'private' },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the create endpoint returned its canonical tag envelope; only the id is read.
  return ((await response.json()) as CreatedTag).tag.id
}

async function closeRollCandidates(page: Page): Promise<void> {
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('roll-candidates-dialog')).toBeHidden()
}

test.describe('Roll tag filters', () => {
  test('an exclude filter removes tagged faces from the pool and the roll', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const tagName = `Skip ${suffix}`
    const keptA = `Tag Filter Kept A ${suffix}`
    const keptB = `Tag Filter Kept B ${suffix}`
    const excluded = `Tag Filter Excluded ${suffix}`
    const tagId = await createTag(page, tagName)
    await createThread(page, { title: keptA, issues_remaining: 2, total_issues: 2 })
    await createThread(page, { title: keptB, issues_remaining: 2, total_issues: 2 })
    await createTaggedThread(page, excluded, tagId)

    await gotoRollPage(page)
    await waitForRollPageReady(page)
    await openRollCandidates(page)
    for (const title of [keptA, keptB, excluded]) {
      await expect(rollPoolThreadByTitle(page, title)).toBeVisible()
    }
    await closeRollCandidates(page)

    // #6938: tag editing lives behind the one Filters control.
    const bar = page.getByTestId('roll-tag-filters')
    await bar.getByRole('button', { name: 'Filters', exact: true }).click()
    const filters = page.getByRole('dialog', { name: 'Roll filters' })
    await expect(filters).toContainText('No tag filters')
    await filters.getByRole('button', { name: 'Filter by tag' }).click()
    await filters
      .getByRole('group', { name: `${tagName} filter` })
      .getByRole('button', { name: 'Exclude' })
      .click()

    const ledger = startRequestLedger(page)
    const saved = page.waitForResponse(
      (response) => new URL(response.url()).pathname.endsWith('/api/v2/roll/tagFilters') && response.request().method() === 'PUT',
    )
    await filters.getByRole('button', { name: 'Save tag filters' }).click()
    expect((await saved).ok()).toBeTruthy()

    const active = filters.getByRole('list', { name: 'Active Roll tag filters' })
    await expect(active).toContainText('Excluding')
    await expect(active).toContainText(tagName)
    await page.keyboard.press('Escape')
    await expect(filters).toBeHidden()
    await expect(bar.getByRole('list', { name: 'Active Roll filters' })).toContainText(tagName)
    await openRollCandidates(page)
    await expect(rollPoolThreadByTitle(page, excluded)).toHaveCount(0)
    await expect(rollPoolThreadByTitle(page, keptA)).toBeVisible()
    await expect(rollPoolThreadByTitle(page, keptB)).toBeVisible()
    await closeRollCandidates(page)
    // The successful save hydrates both scoped Roll resources (request spy).
    expect(ledger.count('GET', '/api/v2/roll/die-state')).toBe(0)
    expect(ledger.count('GET', '/api/v2/roll/eligible-issue-ids')).toBe(0)

    // Every roll under the saved filter lands on an unfiltered series.
    await page.locator('#main-die-3d').click()
    const title = page.getByTestId('comic-header-title')
    await expect(title).toBeVisible({ timeout: 15000 })
    await expect(title).not.toContainText(excluded)
    await expect(title).toContainText(/Tag Filter Kept [AB]/)
  })

  test('Clear tag filters restores the full pool', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const tagName = `Skip ${suffix}`
    const kept = `Tag Filter Kept ${suffix}`
    const excluded = `Tag Filter Excluded ${suffix}`
    const tagId = await createTag(page, tagName)
    await createThread(page, { title: kept, issues_remaining: 2, total_issues: 2 })
    await createTaggedThread(page, excluded, tagId)
    const response = await page.request.put('/api/v2/roll/tagFilters', {
      headers: await authHeaders(page),
      data: { include_tag_ids: [], exclude_tag_ids: [tagId], include_mode: 'any' },
    })
    expect(response.ok(), await response.text()).toBeTruthy()

    await gotoRollPage(page)
    await waitForRollPageReady(page)
    const bar = page.getByTestId('roll-tag-filters')
    await expect(bar.getByRole('list', { name: 'Active Roll filters' })).toContainText(tagName)
    await openRollCandidates(page)
    await expect(rollPoolThreadByTitle(page, excluded)).toHaveCount(0)
    await closeRollCandidates(page)

    await bar.getByRole('button', { name: 'Filters, 1 active' }).click()
    const filters = page.getByRole('dialog', { name: 'Roll filters' })
    await filters.getByRole('button', { name: 'Clear tag filters' }).click()
    await expect(filters).toContainText('No tag filters')
    await page.keyboard.press('Escape')
    await expect(filters).toBeHidden()
    await openRollCandidates(page)
    await expect(rollPoolThreadByTitle(page, excluded)).toBeVisible()
    await expect(rollPoolThreadByTitle(page, kept)).toBeVisible()
  })
})
