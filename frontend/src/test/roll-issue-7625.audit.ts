/**
 * #7625 browser audit: Queue reposition preview and one-step moves.
 *
 * A fresh reader gets five series. Opening Reposition on the first series and
 * moving the slider down one must:
 * - render that series at position 2 in the Preview list,
 * - send `{ position: 2 }` to PATCH /api/v2/queue-entries/{thread_id},
 * - close the dialog before that held PATCH answers,
 * - leave the queue in B, A, C, D, E order.
 *
 * Moving it back up one does the same in reverse. Everything is asserted on
 * the real screen at 390 px and 1440 px widths; no wall-clock sleeps decide a
 * result.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import {
  authHeaders,
  createThread,
  gotoQueue,
  waitForQueueReady,
} from './helpers'

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const TITLES = ['Reposition A', 'Reposition B', 'Reposition C', 'Reposition D', 'Reposition E'] as const

async function queueOrder(page: Page): Promise<string[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get('/api/v2/threads?sort=position&page_size=50', { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: response.json() is untyped; this audit reads only threads[].title from
  // the v2 list it just populated, and an absent title would drop that thread from
  // the filtered order below, failing the assertion instead of passing it.
  const data = (await response.json()) as { threads: Array<{ title: string }> }
  // SAFETY: title is an arbitrary string from that untyped JSON, so the literal
  // TITLES tuple widens to readonly string[] only for the membership test; the
  // runtime array is unchanged and every element is a string.
  return data.threads
    .map((thread) => thread.title)
    .filter((title) => (TITLES as readonly string[]).includes(title))
}

for (const viewport of VIEWPORTS) {
  test(`#7625 reposition previews and lands one step at ${viewport.name}`, async ({ authenticatedPage: page }) => {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    for (const title of TITLES) {
      await createThread(page, { title, issues_remaining: 1, total_issues: 1 })
    }
    await gotoQueue(page)
    await waitForQueueReady(page)
    expect(await queueOrder(page)).toEqual([...TITLES])

    // Hold every reposition PATCH until the test releases it, so "closes
    // immediately" is observable without a real sleep.
    const patchReleases: Array<() => void> = []
    await page.route('**/api/v2/queue-entries/**', async (route) => {
      if (route.request().method() !== 'PATCH') return route.fallback()
      await new Promise<void>((resolve) => { patchReleases.push(resolve) })
      await route.continue()
    })
    const releasePatch = (index: number): void => {
      const release = patchReleases[index]
      if (!release) throw new Error(`No held reposition PATCH at index ${index}`)
      release()
    }

    const openReposition = async (title: string) => {
      const row = page.getByTestId('queue-thread-item').filter({ hasText: title })
      await expect(row).toBeVisible()
      await row.locator('button[aria-label="Series actions"]').click()
      const menu = page.getByRole('menu')
      await expect(menu).toBeVisible()
      await menu.getByRole('menuitem', { name: 'Reposition series' }).click()
      const modal = page.getByTestId('position-slider-modal')
      await expect(modal).toBeVisible()
      return modal
    }

    // Down one: A moves from 1 to 2.
    let modal = await openReposition(TITLES[0])
    let slider = modal.getByRole('slider')
    await expect(slider).toHaveValue('0')
    await slider.press('ArrowRight')
    await expect(slider).toHaveValue('1')
    await expect(
      modal.getByTestId('position-preview-row').filter({ hasText: TITLES[0] }),
    ).toHaveAttribute('data-position', '2')

    let patchResponse = page.waitForResponse(
      (response) => response.request().method() === 'PATCH'
        && response.url().includes('/api/v2/queue-entries/'),
    )
    await modal.getByTestId('position-slider-confirm').click()
    await expect(modal).toBeHidden()
    // The PATCH dispatch trails the dialog close by a few milliseconds, so wait
    // for the route to hold it instead of sampling the array once.
    await expect.poll(() => patchReleases.length).toBe(1)
    releasePatch(0)
    const downRequest = (await patchResponse).request()
    expect(downRequest.postDataJSON()).toEqual({ position: 2 })
    await expect.poll(() => queueOrder(page), { timeout: 15_000 }).toEqual([
      TITLES[1], TITLES[0], TITLES[2], TITLES[3], TITLES[4],
    ])

    // Up one: A moves from 2 back to 1.
    modal = await openReposition(TITLES[0])
    slider = modal.getByRole('slider')
    await expect(slider).toHaveValue('1')
    await slider.press('ArrowLeft')
    await expect(slider).toHaveValue('0')
    await expect(
      modal.getByTestId('position-preview-row').filter({ hasText: TITLES[0] }),
    ).toHaveAttribute('data-position', '1')

    patchResponse = page.waitForResponse(
      (response) => response.request().method() === 'PATCH'
        && response.url().includes('/api/v2/queue-entries/'),
    )
    await modal.getByTestId('position-slider-confirm').click()
    await expect(modal).toBeHidden()
    await expect.poll(() => patchReleases.length).toBe(2)
    releasePatch(1)
    const upRequest = (await patchResponse).request()
    expect(upRequest.postDataJSON()).toEqual({ position: 1 })
    await expect.poll(() => queueOrder(page), { timeout: 15_000 }).toEqual([...TITLES])
  })
}
