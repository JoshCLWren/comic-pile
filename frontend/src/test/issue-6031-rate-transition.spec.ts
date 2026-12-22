/**
 * Issue #6031 / #6638 — forward/reverse die-face to Rate transition.
 *
 * The winner comes from one deterministic `/v2/roll/offer` fixture and is
 * reported by the renderer's own settle signal. These specs observe the
 * presentation stages on the persistent workspace, the exact settled identity
 * and the direct client-side cover URL; no owner data or external service is
 * used and no timer substitutes for the real settle.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures, providerCoverUrl } from './rollTransitionFixtures'

declare global {
  interface Window {
    iss6031Stages?: string[]
    iss6031FlightSrc?: string | null
  }
}

const DENOMINATIONS = [2, 4, 6, 8, 10, 12, 20] as const

async function recordStages(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.iss6031Stages = []
    window.iss6031FlightSrc = null
    const workspace = document.querySelector('[data-testid="roll-workspace"]')
    if (workspace == null) return
    const sample = () => {
      const stage = workspace.getAttribute('data-roll-transition-stage')
      if (stage) window.iss6031Stages?.push(stage)
      const settled = document.querySelector('.dice-3d[data-settled-face]')?.getAttribute('data-settled-face')
      const reverseFace = workspace.getAttribute('data-roll-reverse-face')
      if (reverseFace) window.iss6031Stages?.push(`reverse-face:${reverseFace}`)
      if (settled) window.iss6031Stages?.push(`settled-face:${settled}`)
      const forward = document.querySelector('[data-testid="roll-cover-flight"][data-direction="forward"]')
      const reverse = document.querySelector('[data-testid="roll-cover-flight"][data-direction="reverse"]')
      if (forward) {
        window.iss6031Stages?.push('flight-forward')
        window.iss6031FlightSrc = forward.querySelector('img')?.getAttribute('src') ?? null
      }
      if (reverse) window.iss6031Stages?.push('flight-reverse')
    }
    sample()
    new MutationObserver(sample).observe(workspace, {
      attributes: true,
      attributeFilter: ['data-roll-transition-stage', 'data-roll-reverse-face'],
      childList: true,
      subtree: true,
    })
  })
}

async function stages(page: Page): Promise<string[]> {
  return page.evaluate(() => window.iss6031Stages ?? [])
}

async function rollOnce(page: Page, viewport?: { width: number; height: number }): Promise<void> {
  if (viewport) await page.setViewportSize(viewport)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  // The renderer is lazy-loaded; wait for its real settle surface before roll.
  await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
  await recordStages(page)
  await page.getByTestId('main-die-3d').click()
}

test.describe('Die-face to Rate transition (#6031)', () => {
  test('settles upright, presents the exact face, then expands the direct cover', async ({
    page,
  }, testInfo) => {
    const winner = 4
    const { offers } = await installFixtures(page, { die: 6, winner })
    await rollOnce(page, { width: 1440, height: 900 })

    const workspace = page.getByTestId('roll-workspace')
    await expect(workspace).toHaveAttribute('data-roll-settled-face', String(winner))
    await expect(workspace).toHaveAttribute('data-roll-settled-thread-id', String(winner))
    await expect(workspace).toHaveAttribute('data-roll-settled-issue-id', String(winner * 10))

    await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
    await expect(page.locator('.roll-rate-stage')).toBeVisible()
    await expect(page.getByTestId('read-offer')).toBeVisible()
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-transition-stage',
      'rating',
    )
    await page.screenshot({ path: testInfo.outputPath('6031-rate-1440.png') })

    expect(offers).toHaveLength(1)
    const sequence = await stages(page)
    expect(sequence).toContain(`settled-face:${winner}`)
    expect(sequence).toContain('flight-forward')
    expect(sequence.indexOf('settled')).toBeLessThan(sequence.indexOf('expanding'))
    expect(sequence.indexOf('expanding')).toBeLessThan(sequence.indexOf('rating'))
    const src = await page.evaluate(() => window.iss6031FlightSrc ?? null)
    expect(src?.startsWith('data:image/')).toBe(true)
    expect(src?.includes('/api/')).toBe(false)
  })

  for (const die of DENOMINATIONS) {
    test(`d${die} settles and reveals the complete rectangular cover`, async ({ page }) => {
      const winner = die === 2 ? 2 : die
      const { offers } = await installFixtures(page, { die, winner })
      await rollOnce(page, { width: 1440, height: 900 })

      const workspace = page.getByTestId('roll-workspace')
      await expect(workspace).toHaveAttribute('data-roll-settled-face', String(winner))
      await expect(workspace).toHaveAttribute('data-roll-settled-thread-id', String(winner))
      await expect(page.locator('.roll-rate-art-image img')).toBeVisible()
      await expect(workspace).toHaveAttribute('data-roll-transition-stage', 'rating')
      expect((await stages(page)).filter((stage) => stage === 'settled')).toHaveLength(1)
      expect(offers).toHaveLength(1)
    })
  }

  test('reverse animates toward the exact face still in the pool', async ({ page }) => {
    const winner = 6
    const { offers } = await installFixtures(page, { die: 6, winner })
    await rollOnce(page, { width: 1024, height: 768 })
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-transition-stage',
      'rating',
    )

    await page.getByTestId('cancel-roll').click()
    const workspace = page.getByTestId('roll-workspace')
    await expect.poll(async () =>
      (await stages(page)).some((step) => step.startsWith('reverse-face')),
    ).toBe(true)
    // The flight mounts one frame after the face marker; wait for both.
    await expect.poll(async () => (await stages(page)).includes('flight-reverse')).toBe(true)
    const sequence = await stages(page)
    expect(sequence).toContain(`reverse-face:${winner}`)
    expect(sequence).toContain('flight-reverse')
    expect(offers).toHaveLength(1)
  })

  test('reverse returns directly without artwork instead of fading', async ({ page }) => {
    const { offers } = await installFixtures(page, { die: 6, winner: 2, missingArt: true })
    await rollOnce(page, { width: 390, height: 844 })
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-transition-stage',
      'rating',
    )
    await page.getByTestId('cancel-roll').click()
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-transition-stage',
      'idle',
    )
    const sequence = await stages(page)
    expect(sequence).not.toContain('flight-reverse')
    expect(sequence).not.toContain('fade')
    expect(offers).toHaveLength(1)
  })

  test('reduced motion keeps the readable pause but skips both decorative flights', async ({ page }) => {
    const winner = 3
    const { offers } = await installFixtures(page, { die: 6, winner })
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await rollOnce(page, { width: 390, height: 844 })

    const workspace = page.getByTestId('roll-workspace')
    await expect(workspace).toHaveAttribute('data-roll-settled-face', String(winner))
    await expect(page.locator('.roll-rate-stage')).toBeVisible()
    const sequence = await stages(page)
    // The settled face is held readable before Rate; only the expansion flight
    // is decorative and must stay absent.
    expect(sequence).toContain('settled')
    expect(sequence).not.toContain('expanding')
    await expect(page.getByTestId('roll-cover-flight')).toHaveCount(0)
    expect(offers).toHaveLength(1)
  })

  test('missing artwork reaches Rate without a flight or extra offer', async ({ page }) => {
    const winner = 2
    const { offers } = await installFixtures(page, { die: 6, winner, missingArt: true })
    await rollOnce(page, { width: 320, height: 568 })

    const workspace = page.getByTestId('roll-workspace')
    await expect(workspace).toHaveAttribute('data-roll-settled-face', String(winner))
    await expect(workspace).toHaveAttribute('data-roll-transition-stage', 'rating')
    await expect(page.getByTestId('roll-cover-flight')).toHaveCount(0)
    await expect(page.getByTestId('roll-rate-art')).toBeVisible()
    await expect(page.getByTestId('roll-rate-warm-cover')).toHaveCount(0)
    await expect(page.getByTestId('read-offer')).toBeVisible()
    expect(offers).toHaveLength(1)
  })

  test('keyboard activation settles once and repeated keys add no offer', async ({ page }) => {
    const winner = 7
    const { offers } = await installFixtures(page, { die: 20, winner })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    const button = page.getByTestId('main-die-3d')
    await expect(button).toBeVisible()
    await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
    await button.focus()
    await page.keyboard.press('Enter')
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-settled-face',
      String(winner),
    )
    await page.keyboard.press('Enter')
    await page.keyboard.press('Space')
    expect(offers).toHaveLength(1)
  })
})

