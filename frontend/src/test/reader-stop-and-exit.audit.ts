import { setTimeout as delay } from 'node:timers/promises'
import { expect, test } from './fixtures'
import { authHeaders, createThread } from './helpers'
import { openRollManualRead } from './directReadRunSupport'

for (const viewport of [{ width: 390, height: 700 }, { width: 1440, height: 900 }]) {
  test(`#7712 direct reader exits and stops one exact series at ${viewport.width}px`, async ({ authenticatedPage: page }) => {
    await page.setViewportSize(viewport)
    let offers = 0
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') {
        offers++
        await delay(2000)
      }
      await route.fallback()
    })
    const title = 'Exiles'
    const target = await createThread(page, { title, issues_remaining: 3, total_issues: 3 })
    const kept = await createThread(page, { title: 'Other owned series', issues_remaining: 2, total_issues: 2 })
    const headers = await authHeaders(page)
    const eligible = async () => {
      const res = await page.request.get('/api/v2/roll/eligible-issue-ids', { headers })
      expect(res.ok()).toBe(true)
      return (await res.json()).thread_ids
    }
    const queue = async () => {
      const res = await page.request.get('/api/v2/threads?collection=active&page_size=50', { headers })
      expect(res.ok()).toBe(true)
      return (await res.json()).threads.map((row: { id: number }) => row.id)
    }
    for (const ids of [await eligible(), await queue()]) {
      expect(ids).toEqual(expect.arrayContaining([target.id, kept.id]))
    }
    const reader = await openRollManualRead(page, title)
    await expect(reader.getByRole('heading', { name: 'Exiles #1', exact: true }).first()).toBeVisible()
    expect((await reader.innerText()).trim().split('\n')[0]).toBe('Exiles #1')
    await expect(reader.getByText('Rate it when you finish. Nothing is saved until you save.')).toBeVisible()
    const picker = reader.getByRole('link', { name: 'Choose another owned issue' })
    const stop = reader.getByRole('button', { name: 'Stop reading Exiles' })
    await expect(picker).toBeInViewport({ ratio: 1 })
    await expect(stop).toBeInViewport({ ratio: 1 })
    const save = reader.getByRole('button', { name: 'Mark read and save', exact: true })
    await expect(save).toBeDisabled()
    await expect(save).toHaveCSS('text-transform', 'none')
    await expect(save).toHaveAccessibleDescription('Pick a rating first.')
    await reader.getByRole('slider').press('ArrowRight')
    await expect(save).toBeEnabled()
    await expect(page.getByRole('button', { name: /^(Cancel reading|Go to My Comics)$/ })).toHaveCount(0)
    const back = reader.getByRole('button', { name: 'Back', exact: true })
    await expect(back).toHaveCount(1)
    await back.click()
    await expect(reader).toHaveCount(0)
    await expect(page.getByTestId('roll-candidate-actions-modal')).toHaveCount(0)
    await expect(page.getByTestId('roll-candidates-dialog')).toHaveCount(0)
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
    await openRollManualRead(page, title)
    let writes = 0
    page.on('request', req => {
      if (req.method() === 'POST' && new URL(req.url()).pathname.endsWith('/queue-exclusions:stopReadingSeries')) writes++
    })
    await stop.click()
    const confirmation = page.getByRole('dialog')
    await expect(confirmation).toHaveCount(1)
    expect(writes).toBe(0)
    await confirmation.getByRole('button', { name: 'Stop reading “Exiles”', exact: true }).click()
    await expect(reader).toHaveCount(0)
    expect(writes).toBe(1)
    expect(offers).toBe(0)
    for (const ids of [await eligible(), await queue()]) {
      expect(ids).not.toContain(target.id)
      expect(ids).toContain(kept.id)
    }
  })
}
