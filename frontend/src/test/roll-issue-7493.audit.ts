import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`a delayed offer explains snoozing before the reader chooses at ${viewport.width}px (#7493)`, async ({ page }) => {
    const viewportOffer = page.getByRole('region', { name: 'Your next comic' })
    let releaseOffer!: () => void
    const gate = new Promise<void>(resolve => { releaseOffer = resolve })
    const first = { threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1 }
    await page.route('**/api/v2/roll/offer*', async route => { await gate; await route.fallback() })
    await page.route((url) => url.pathname === '/api/v2/roll/unsnooze', route => route.fulfill({
      json: { restored: false, unsnoozed_thread_id: 1, die_size: 6 },
    }))
    await openRollPage(page, viewport, { value: 6 }, { offers: [
      first, { threadId: 2, issueId: 20, title: 'Stage Comic 2', issueNumber: '1', result: 2, snoozedThreadId: 1 },
    ] })
    // Derive the replacement pool from the actual reader request. The fixture does not
    // silently change eligibility on click or synthesize a restore when Undo is tapped.
    const eligiblePath = '/api/v2/roll/eligible-issue-ids'
    await page.route('**' + eligiblePath + '*', async route => {
      const snoozed = new URL(route.request().url()).searchParams.get('snoozed')
      const ids = [1, 2, 3, 4, 5, 6].filter(id => !snoozed?.split(',').includes(String(id)))
      await route.fulfill({ json: { die: 6, thread_ids: ids, issue_ids: ids.map(id => id * 10), pool_reason: 'ready' } })
    })
    const requested = page.waitForRequest(r => r.method() === 'POST' && new URL(r.url()).pathname === '/api/v2/roll/offer')
    await page.getByTestId('main-die-3d').click()
    await requested
    await expect(viewportOffer).toHaveCount(0)
    releaseOffer()
    await expect(viewportOffer.getByRole('heading')).toContainText('Stage Comic 1')
    const snooze = page.getByRole('button', { name: 'Snooze & roll again', exact: true })
    const cancel = page.getByRole('button', { name: 'Cancel', exact: true })
    const explanation = 'This series stays out of rolls until tomorrow.'
    const note = page.getByText(explanation, { exact: true })
    await expect(snooze).toBeEnabled()
    await expect(cancel).toBeEnabled()
    await expect(snooze).toHaveAccessibleDescription(explanation)
    await note.scrollIntoViewIfNeeded()
    await expect(snooze).toBeInViewport({ ratio: 1 })
    await expect(note).toBeInViewport({ ratio: 1 })
    const excluded = page.waitForResponse(r => {
      const url = new URL(r.url())
      return url.pathname === eligiblePath && url.searchParams.get('snoozed') === '1'
    })
    await snooze.click()
    await expect(viewportOffer.getByRole('heading')).toContainText('Stage Comic 2')
    await expect(page.getByText('Stage Comic 1 #1 snoozed until tomorrow.', { exact: true })).toBeVisible()
    const snoozeCookie = async () => (await page.context().cookies()).find(c => c.name === 'comicpile_roll_snoozes')?.value
    await expect.poll(snoozeCookie).toBe(encodeURIComponent('[1]'))
    expect((await (await excluded).json()).issue_ids).not.toContain(10)
    const restored = page.waitForResponse(r => {
      const url = new URL(r.url())
      return url.pathname === eligiblePath && !url.searchParams.has('snoozed')
    })
    const undo = page.waitForRequest(r => r.method() === 'POST' && new URL(r.url()).pathname === '/api/v2/roll/unsnooze')
    await page.getByRole('button', { name: 'Undo', exact: true }).click()
    expect((await undo).postDataJSON()).toMatchObject({ thread_id: 1 })
    expect((await (await restored).json()).issue_ids).toContain(10)
    await expect.poll(async () => decodeURIComponent((await snoozeCookie()) ?? '[]')).toBe('[]')
  })
}
