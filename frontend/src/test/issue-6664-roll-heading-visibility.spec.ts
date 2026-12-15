/**
 * Issue #6664 — rendered Roll heading visibility across the mobile breakpoint.
 *
 * The unit-level chrome test only proves the responsive utility tokens are
 * wired; jsdom has no layout engine and no Tailwind stylesheet, so it cannot
 * prove that the oversized title is actually clipped on a phone or restored on
 * desktop. This spec measures the real heading in Chromium at both widths while
 * the fixture harness keeps every API response in memory (no owner data is
 * read or written and no production service is contacted).
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { rollMoreActionsTrigger } from './rollMoreActions'

const PHONE = { width: 390, height: 844 }
const DESKTOP = { width: 1440, height: 900 }

type HeadingState = {
  position: string
  overflow: string
  /** Tailwind v4 uses `clip: rect(...)`; tolerate `clip-path` implementations too. */
  clipped: boolean
  fontSize: number
  width: number
  height: number
}

async function readHeading(page: Page): Promise<HeadingState> {
  const heading = page.getByRole('heading', { name: 'Roll', level: 1, exact: true })
  // A clipped (`sr-only`) heading stays in the accessibility tree at both
  // widths: it is not display:none, visibility:hidden or aria-hidden.
  await expect(heading).toHaveCount(1)
  await expect(heading).toHaveAccessibleName('Roll')
  return heading.evaluate((element) => {
    const style = getComputedStyle(element)
    const box = element.getBoundingClientRect()
    return {
      position: style.position,
      overflow: style.overflow,
      clipped: style.clip !== 'auto' || style.clipPath !== 'none',
      fontSize: Number.parseFloat(style.fontSize),
      width: box.width,
      height: box.height,
    }
  })
}

test('Roll title is clipped on a phone and restored on desktop, accessible at both (#6664)', async ({ page }) => {
  await openRollPage(page, PHONE)

  const phone = await readHeading(page)
  // The oversized title is visually quiet on a 390px phone: a 1x1 clipped box,
  // not the ~24px heading a reader sees on desktop.
  expect(phone.width).toBeLessThanOrEqual(1)
  expect(phone.height).toBeLessThanOrEqual(1)
  expect(phone.position).toBe('absolute')
  expect(phone.overflow).toBe('hidden')
  expect(phone.clipped).toBe(true)

  // Heading-only change: the die, candidates and controls are untouched.
  // Pick manually lives in the More Roll actions menu (#6939), not a button.
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
  await expect(rollMoreActionsTrigger(page)).toBeVisible()
  await rollMoreActionsTrigger(page).click()
  await expect(page.getByRole('menuitem', { name: 'Pick manually', exact: true })).toBeVisible()
  await page.keyboard.press('Escape')

  // Resizing crosses the canonical md boundary in CSS alone: no reload and no
  // request behavior changes. The desktop title keeps its normal dimensions.
  await page.setViewportSize(DESKTOP)
  const desktop = await readHeading(page)
  expect(desktop.width).toBeGreaterThan(30)
  expect(desktop.height).toBeGreaterThan(20)
  expect(desktop.fontSize).toBeGreaterThan(phone.fontSize)
  expect(desktop.position).toBe('static')
  expect(desktop.overflow).toBe('visible')
  expect(desktop.clipped).toBe(false)
  await expect(
    page.getByRole('heading', { name: 'Roll', level: 1, exact: true }),
  ).toBeVisible()

  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
  await expect(rollMoreActionsTrigger(page)).toBeVisible()
})
