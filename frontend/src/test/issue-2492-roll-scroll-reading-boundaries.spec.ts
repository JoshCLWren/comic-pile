/**
 * ISSUE-2492: Rolling must never leave the reader partway through the
 * reading-boundaries content that loads asynchronously after a roll.
 *
 * A comic with reading boundaries exposes reader-context content (local chain,
 * paths, edges) that arrives asynchronously after the rating view anchors.
 * The late content mounts inside the rating surface and grows the page while
 * the enter transition is settling, which can carry the viewport into the
 * middle of the reading boundaries. These specs roll a comic that exposes
 * reading-context content and verify the rating surface start still lands at
 * the top of the viewport with the cover art and decisions visible at every
 * supported viewport class.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, readAppScrollState, scrollAppTo, waitForRollPageReady } from './helpers'

const VIEWPORTS = [
  { name: 'phone portrait', width: 390, height: 844 },
  { name: 'tablet portrait', width: 768, height: 1024 },
  { name: 'tablet landscape', width: 1024, height: 768 },
  { name: 'wide desktop', width: 1536, height: 864 },
]

test.describe('issue #2492: fresh roll keeps the rating start at the top when reading boundaries load', () => {
  for (const viewport of VIEWPORTS) {
    test(`stays at the cover art and decisions after reading boundaries load on ${viewport.name}`, async ({
      authenticatedPage,
    }) => {
      const page = authenticatedPage
      await page.setViewportSize({ width: viewport.width, height: viewport.height })

      // Enough threads to make the Roll page tall enough to scroll. Each thread
      // owns issues so whichever comic is rolled exposes reader-context
      // "reading boundaries" content that loads after the rating view anchors.
      for (let index = 0; index < 3; index++) {
        await createThread(page, {
          title: `Reading Boundaries Thread ${index + 1}`,
          issues_remaining: 10,
          total_issues: 10,
        })
      }

      await gotoRollPage(page)
      await waitForRollPageReady(page)

      // Verify that the real app scroller can move. The document itself is
      // intentionally non-scrollable; #root owns the scroll position.
      // The idle Roll page now fits the viewport, so a spacer stands in for
      // taller content: without it no stale scroll offset could exist.
      await page.evaluate(() => {
        const spacer = document.createElement('div')
        spacer.style.cssText = 'height: 1200px; flex-shrink: 0'
        document.querySelector('#root')?.appendChild(spacer)
      })
      const initialScroll = await readAppScrollState(page)
      expect(initialScroll.rootScrollHeight).toBeGreaterThan(initialScroll.rootClientHeight)

      // Start from a non-zero scroll position so the fresh roll must move the
      // viewport to the rating surface start.
      await scrollAppTo(page, 380)
      const preRollOffset = (await readAppScrollState(page)).rootScrollTop
      expect(preRollOffset).toBeGreaterThan(0)

      // Dispatch the click without Playwright's auto-scroll normalization so
      // the pre-roll offset survives through the in-place transition.
      await page.locator('#main-die-3d').dispatchEvent('click')

      // The roll resolves into the rating view for the selected comic.
      await page.getByRole('button', { name: 'Read it', exact: true }).click()
      await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
      await expect(page.getByTestId('rating-view-top')).toBeVisible()

      // Reading-boundaries content loads asynchronously into the rating
      // surface; wait for it so any late layout growth is represented before
      // the final position is asserted.
      await expect(page.getByTestId('rating-region-reading-optional')).toBeVisible({ timeout: 20000 })

      // The rating surface start must still be at the top of the viewport with
      // the cover art and decisions visible, never the middle of the reading
      // boundaries that mounted during the transition.
      // The live shell keeps the roll header above the rating surface, so the
      // anchor invariant is a top-of-scroller offset, not a zero box offset.
      await page.waitForFunction(() => {
        const top = document.querySelector('[data-testid="rating-view-top"]')
        if (!top || top.getBoundingClientRect().height === 0) return false
        const offset = top.getBoundingClientRect().top
        return offset >= -8 && offset <= 200
      }, undefined, { timeout: 10000 })

      const comicRegion = page.getByTestId('rating-region-comic')
      await expect(comicRegion).toBeVisible()
      const comicBox = await comicRegion.boundingBox()
      const viewportHeight = page.viewportSize()?.height ?? viewport.height
      expect(comicBox).not.toBeNull()
      expect(comicBox!.y).toBeGreaterThanOrEqual(0)
      expect(comicBox!.y).toBeLessThan(viewportHeight)
    })
  }
})