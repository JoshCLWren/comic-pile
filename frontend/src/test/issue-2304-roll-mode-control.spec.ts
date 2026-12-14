/**
 * Issue #2304 acceptance: the mobile Pile Roller header must communicate a
 * single roll-mode grammar at phone widths.
 *
 * Regression context: on iPhone Safari the header row showed `d4 AUTO`
 * (accent text on a dark outlined control) next to a large solid-orange
 * `PICK MANUALLY` button whose fill read as the selected state even though
 * automatic mode was active. The convention is:
 *   - no header control borrows the solid `--theme-primary-action` fill to
 *     show state (#6937 retired the old solid phone die button);
 *   - the die-size trigger and `Pick manually` stay neutral outlined
 *     actions with muted text;
 *   - `Pick manually` is an outlined action (never a solid selected state).
 *
 * These browser checks assert the *rendered* fill, not class names, and only
 * consider visible controls at a phone viewport so a future class reshuffle
 * cannot silently regress the state grammar.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread } from './helpers'

const PHONE_VIEWPORT = { width: 390, height: 844 }

async function headerControlSnapshot(page: Page): Promise<{
  primaryActionRgb: string
  solidCount: number
  solidLabel: string | null
  pickManually: { backgroundColor: string; hasDialog: boolean }
  dieControl: { label: string; hasMenu: boolean; backgroundColor: string }
}> {
  return page.evaluate(() => {
    const probe = document.createElement('div')
    document.body.appendChild(probe)
    probe.style.backgroundColor = 'var(--theme-primary-action)'
    const primaryActionRgb = getComputedStyle(probe).backgroundColor
    probe.remove()

    const visible = (element: Element): boolean => {
      const rect = element.getBoundingClientRect()
      return rect.width > 0 && rect.height > 0
    }

    const headerButtons = Array.from(document.querySelectorAll('header button')).filter(visible)
    const solidButtons = headerButtons.filter(
      (button) => getComputedStyle(button).backgroundColor === primaryActionRgb,
    )

    // SAFETY: the selector matches only the control the component rendered
    const pickManually = document.querySelector('[data-roll-primary-action="pick-manually"]') as HTMLButtonElement | null
    // SAFETY: the role=tab selector matches only the tab buttons this component renders
    const dieControl = Array.from(document.querySelectorAll('header button')).find(
      (button) => button.getAttribute('aria-label')?.startsWith('Current die d') ?? false,
    ) as HTMLButtonElement | null

    return {
      primaryActionRgb,
      solidCount: solidButtons.length,
      solidLabel: solidButtons[0]?.textContent?.trim() ?? null,
      pickManually: {
        backgroundColor: pickManually ? getComputedStyle(pickManually).backgroundColor : '',
        hasDialog: pickManually?.getAttribute('aria-haspopup') === 'dialog',
      },
      dieControl: {
        label: dieControl?.getAttribute('aria-label') ?? '',
        hasMenu: dieControl?.getAttribute('aria-haspopup') === 'menu',
        backgroundColor: dieControl ? getComputedStyle(dieControl).backgroundColor : '',
      },
    }
  })
}

test.describe('Roll-mode control state grammar at phone width (#2304)', () => {
  test('no header control is solid-filled for die state; Pick manually stays an outlined action', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, { title: 'Mode Grammar Thread', issues_remaining: 2, total_issues: 2 })

    await page.setViewportSize(PHONE_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#die-selector')).toBeVisible()

    const snapshot = await headerControlSnapshot(page)

    expect(snapshot.primaryActionRgb).not.toBe('')
    // #6937: showing the current die is not a selected mode, so no visible
    // header control carries the solid active fill for it.
    expect(snapshot.solidCount, `expected no solid active control, got ${snapshot.solidCount}`).toBe(0)
    expect(snapshot.dieControl.backgroundColor).not.toBe(snapshot.primaryActionRgb)
    expect(snapshot.pickManually.backgroundColor).not.toBe(snapshot.primaryActionRgb)

    // The die control is one compact menu trigger named for the current
    // die; there is no automatic/manual mode any more (#4353), and size
    // selection no longer opens the Reset Dice dialog (#6937).
    expect(snapshot.dieControl.hasMenu).toBe(true)
    expect(snapshot.dieControl.label).toMatch(/^Current die d\d+$/)
  })

  test('Pick Manually opens the override dialog instead of being a selected mode', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, { title: 'Override Dialog Thread', issues_remaining: 2, total_issues: 2 })

    await page.setViewportSize(PHONE_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('[data-roll-primary-action="pick-manually"]')).toBeVisible()

    const snapshot = await headerControlSnapshot(page)
    expect(snapshot.pickManually.hasDialog).toBe(true)

    await page.locator('[data-roll-primary-action="pick-manually"]').click()
    await expect(page.getByRole('dialog', { name: 'Pick manually' })).toBeVisible()
  })
})
