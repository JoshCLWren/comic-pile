/**
 * Issue #6032: one discoverable, exact-issue activation target per Roll
 * candidate. These authenticated Chromium checks verify painted hit targets,
 * keyboard activation, and the shared action surface at desktop, tablet and
 * phone widths. No roll or persistence action may happen on inspection.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, getFirstIssueId, gotoRollPage } from './helpers'

for (const width of [1760, 820, 390]) {
  test(`one exact-issue Roll target opens the shared surface at ${width}px`, async (
    { authenticatedPage },
    testInfo,
  ) => {
    const page = authenticatedPage
    await page.setViewportSize({ width, height: 900 })
    const title = `Unified Roll Actions ${width}`
    const thread = await createThread(page, {
      title,
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)

    const exactIssueId = await getFirstIssueId(page, thread.id)
    expect(exactIssueId).toBeGreaterThan(0)

    // The eligible faces stay reachable through the compact candidate picker;
    // each row is exactly one native activation target for one owned issue.
    await page.getByTestId('roll-candidates-trigger').click()
    const dialog = page.getByTestId('roll-candidates-dialog')
    await expect(dialog).toBeVisible()
    const face = dialog.getByRole('button', { name: new RegExp(`^Die face \\d+: ${title}`) })
    await expect(face).toBeVisible()
    expect(await face.count()).toBe(1)
    await expect(face).toHaveAttribute('aria-haspopup', 'dialog')
    await expect(face).toHaveAttribute('aria-label', /issue 1\b/i)
    expect(await face.locator('button, [role="button"]').count()).toBe(0)
    expect(await page.locator('[data-roll-primary-action="roll"]').count()).toBe(1)

    async function paintedHit() {
      return face.evaluate((node) => {
        const rect = node.getBoundingClientRect()
        const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2)
        return {
          insideTarget: hit === node || node.contains(hit),
          targetTag: node.tagName,
          nestedInteractive: node.querySelectorAll('button, [role="button"]').length,
        }
      })
    }

    expect(await paintedHit()).toEqual({
      insideTarget: true,
      targetTag: 'BUTTON',
      nestedInteractive: 0,
    })
    await page.screenshot({ path: testInfo.outputPath(`roll-target-${width}-idle.png`) })

    await face.hover()
    expect(await paintedHit()).toEqual({
      insideTarget: true,
      targetTag: 'BUTTON',
      nestedInteractive: 0,
    })
    await page.screenshot({ path: testInfo.outputPath(`roll-target-${width}-hover.png`) })

    const mutations: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'GET' || request.method() === 'HEAD' || request.method() === 'OPTIONS') return
      const path = new URL(request.url()).pathname
      mutations.push(`${request.method()} ${path}`)
    })

    await face.focus()
    await page.screenshot({ path: testInfo.outputPath(`roll-target-${width}-focus.png`) })
    if (width === 390) {
      await page.keyboard.press('Space')
    } else {
      await page.keyboard.press('Enter')
    }

    const actions = page.getByTestId('roll-candidate-actions-modal')
    await expect(actions).toBeVisible()
    // The picker stays mounted beneath the sheet (#7713), so the two layers
    // are both on the page; assert each by its own test id.
    await expect(page.getByTestId('roll-candidates-dialog')).toBeVisible()
    await expect(page.getByTestId('direct-read-issue-panel')).toHaveCount(0)
    await expect(actions.getByTestId('roll-candidate-exact-identity')).toContainText(
      `issue id ${exactIssueId}`,
    )
    await expect(actions).toContainText(title)
    await expect(actions.getByRole('button', { name: /^Read now$/i })).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath(`roll-target-${width}-modal.png`) })

    const modalBox = await actions.boundingBox()
    expect(modalBox).not.toBeNull()
    if (width === 390) {
      // Modal uses the bottom-sheet presentation on phone widths: the shared
      // 1rem overlay inset remains, but the sheet reaches the bottom edge.
      expect(modalBox!.x).toBeLessThanOrEqual(20)
      expect(modalBox!.y + modalBox!.height).toBeGreaterThanOrEqual(900 - 20)
    } else {
      expect(modalBox!.width).toBeLessThanOrEqual(width)
      expect(modalBox!.y).toBeGreaterThanOrEqual(0)
    }

    await actions.getByRole('button', { name: 'Close modal' }).click()
    await expect(actions).toHaveCount(0)
    // Closing the sheet leaves the picker underneath open (#7713); close it too
    // so the test still ends with no dialog on the page.
    await page.getByTestId('roll-candidates-dialog').getByRole('button', { name: 'Close modal' }).click()
    await expect(page.getByRole('dialog')).toHaveCount(0)
    expect(mutations).toEqual([])
  })
}
