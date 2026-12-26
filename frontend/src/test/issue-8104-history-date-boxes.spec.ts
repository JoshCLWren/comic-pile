/**
 * Issue #8104: the From and To date boxes on History must stay inside their
 * filter card at phone widths in both Light and Dark.
 *
 * iOS WebKit gives native date inputs an intrinsic width that ignores w-full;
 * the shared date-field rule drops that native appearance so the boxes take
 * the card width. This browser test pins the rendered geometry at 375 and
 * 390 px in both modes.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'

const WIDTHS = [
  { width: 375, height: 812 },
  { width: 390, height: 844 },
] as const
const MODES = ['light', 'dark'] as const

test('History From and To date boxes fit inside their card at phone widths in light and dark (#8104)', async ({
  authenticatedPage,
}) => {
  const page = authenticatedPage

  for (const mode of MODES) {
    for (const viewport of WIDTHS) {
      await page.evaluate((selectedMode) => {
        localStorage.setItem(
          'comic-pile-appearance:v1',
          JSON.stringify({ version: 1, mode: selectedMode }),
        )
      }, mode)
      await page.setViewportSize(viewport)
      await page.goto('/history', { waitUntil: 'domcontentloaded' })

      await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', mode)
      await expect(page.getByLabel('From date')).toBeVisible()
      await expect(page.getByLabel('To date')).toBeVisible()
      await page.evaluate(async () => {
        await document.fonts.ready
      })

      const geometry = await page.evaluate(() => {
        const card = document.querySelector<HTMLElement>('section[aria-label="Filter activity"]')
        const fromInput = document.querySelector<HTMLElement>('#activity-date-from')
        const toInput = document.querySelector<HTMLElement>('#activity-date-to')
        if (!card || !fromInput || !toInput) return null

        const rectOf = (element: HTMLElement) => {
          const rect = element.getBoundingClientRect()
          return {
            left: rect.left,
            right: rect.right,
            width: rect.width,
          }
        }

        return {
          viewportWidth: window.innerWidth,
          scrollWidth: document.documentElement.scrollWidth,
          card: rectOf(card),
          from: rectOf(fromInput),
          to: rectOf(toInput),
          fromAppearance: getComputedStyle(fromInput).appearance,
          toAppearance: getComputedStyle(toInput).appearance,
        }
      })

      expect(geometry, `${mode} ${viewport.width}px: filter card and date inputs must render`).not.toBeNull()
      const measured = geometry!
      expect(
        measured.scrollWidth,
        `${mode} ${viewport.width}px: the page must not scroll horizontally`,
      ).toBeLessThanOrEqual(measured.viewportWidth)
      expect(measured.fromAppearance, `${mode} ${viewport.width}px: From date drops native sizing`).toBe('none')
      expect(measured.toAppearance, `${mode} ${viewport.width}px: To date drops native sizing`).toBe('none')

      for (const [label, input] of [
        ['From date', measured.from],
        ['To date', measured.to],
      ] as const) {
        expect(input.width, `${mode} ${viewport.width}px: ${label} must have width`).toBeGreaterThan(0)
        expect(input.left, `${mode} ${viewport.width}px: ${label} left stays inside card`)
          .toBeGreaterThanOrEqual(measured.card.left)
        expect(input.right, `${mode} ${viewport.width}px: ${label} right stays inside card`)
          .toBeLessThanOrEqual(measured.card.right)
        expect(input.right, `${mode} ${viewport.width}px: ${label} right stays inside viewport`)
          .toBeLessThanOrEqual(measured.viewportWidth)
      }
    }
  }
})
