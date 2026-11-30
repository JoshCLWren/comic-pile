/**
 * Issue #6046 — rendered Roll motion against production components.
 *
 * Deterministic API fixtures supply the pool and the authoritative offer; no
 * owner data is read or written and no Math.random winner is involved. The
 * browser sequence is read from the renderer's own clock attributes so idle
 * motion, acceleration, deceleration and the exact settled face are observable
 * even though the die unmounts when Rate opens.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

declare global {
  interface Window {
    iss6046Sequence?: string[]
  }
}

import { DICE, VIEWPORTS, installFixtures } from './rollTransitionFixtures'


async function rotation(page: Page): Promise<string | null> {
  return page.locator('.dice-3d[data-die-rotation]').first().getAttribute('data-die-rotation')
}

async function recordSequence(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.iss6046Sequence = []
    const die = document.querySelector('.dice-3d')
    if (die == null) return
    const sample = () => {
      const value = die.getAttribute('data-motion')
      const settled = die.getAttribute('data-settled-face')
      if (value) window.iss6046Sequence?.push(value)
      if (settled) window.iss6046Sequence?.push(`settled-face:${settled}`)
    }
    sample()
    new MutationObserver(sample).observe(die, {
      attributes: true,
      attributeFilter: ['data-motion', 'data-settled-face'],
    })
  })
}

async function sequence(page: Page): Promise<string[]> {
  return page.evaluate(() => window.iss6046Sequence ?? [])
}

for (const viewport of VIEWPORTS) {
  for (const die of DICE) {
    test(`idle rotation and exact d${die} settle at ${viewport.name}`, async ({ page }) => {
      const winner = die === 2 ? 2 : die
      const { offers } = await installFixtures(page, { die, winner })
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/', { waitUntil: 'domcontentloaded' })

      const dieRoot = page.locator('.dice-3d[data-motion]')
      await expect(dieRoot).toBeVisible()
      await expect(dieRoot).toHaveAttribute('data-motion', 'idle')
      const before = await rotation(page)
      await page.waitForTimeout(140)
      expect(await rotation(page)).not.toBe(before)

      await recordSequence(page)
      const button = page.getByTestId('main-die-3d')
      if (viewport.name.startsWith('mobile')) {
        const box = await button.boundingBox()
        if (box == null) throw new Error('die has no touch target')
        await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2)
      } else {
        await button.click()
      }

      await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', String(winner))
      await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-thread-id', String(winner))
      expect(offers).toHaveLength(1)
      const steps = await sequence(page)
      expect(steps).toContain('spin')
      expect(steps).toContain('settled')
      expect(steps).toContain(`settled-face:${winner}`)
      await expect(page.locator('#main-die-3d')).toHaveCount(0)
      await expect(page.locator('.roll-rate-stage')).toBeVisible()
    })
  }
}

test('keyboard activation settles once and repeated taps never issue a second offer', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 20, winner: 17 })
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const button = page.getByTestId('main-die-3d')
  await expect(button).toBeVisible()
  await button.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '17')
  await page.keyboard.press('Enter')
  await page.keyboard.press('Space')
  expect(offers).toHaveLength(1)
})

test('reduced motion reaches the same exact winner without an idle spin', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 6, winner: 4 })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const dieRoot = page.locator('.dice-3d[data-motion]')
  await expect(dieRoot).toBeVisible()
  const before = await rotation(page)
  await page.waitForTimeout(140)
  expect(await rotation(page)).toBe(before)
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '4')
  expect(offers).toHaveLength(1)
})

test('hidden page pauses idle motion and ResizeObserver keeps the renderer alive', async ({ page }) => {
  await installFixtures(page, { die: 12, winner: 1 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const dieRoot = page.locator('.dice-3d[data-motion]')
  await expect(dieRoot).toBeVisible()
  await page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' })
    document.dispatchEvent(new Event('visibilitychange'))
  })
  const hiddenRotation = await rotation(page)
  await page.waitForTimeout(140)
  expect(await rotation(page)).toBe(hiddenRotation)
  await page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' })
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.waitForTimeout(140)
  expect(await rotation(page)).not.toBe(hiddenRotation)
  await page.setViewportSize({ width: 1024, height: 768 })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  expect(await rotation(page)).not.toBeNull()
})

test('missing artwork and WebGL fallback still report the exact winner', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 6, winner: 3, missingArt: true })
  await page.addInitScript(() => {
    const original = HTMLCanvasElement.prototype.getContext
    Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
      configurable: true,
      value: function getContext(this: HTMLCanvasElement, contextId: string, ...rest: unknown[]) {
        if (contextId.includes('webgl')) return null
        // SAFETY: the captured provider is the browser's original getContext; forwarding the same id and options keeps every non-WebGL context intact.
        const provider = original as (id: string, ...options: unknown[]) => RenderingContext | null
        return provider.call(this, contextId, ...rest)
      },
    })
  })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('dice-3d-fallback')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '3')
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-thread-id', '3')
  expect(offers).toHaveLength(1)
})
