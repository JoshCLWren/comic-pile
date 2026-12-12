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
import {
  installFixtures,
  providerCoverUrl,
  VIEWPORTS,
  type FixtureOptions,
} from './rollTransitionFixtures'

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

/** Install fixtures, roll, and wait for the canonical Rate workspace. */
async function rollIntoRate(
  page: Page,
  options: FixtureOptions,
  viewport?: { width: number; height: number },
): Promise<{ offers: Array<{ thread_id: number; result: number }>; rateWrites: string[] }> {
  const fixtures = await installFixtures(page, options)
  await rollOnce(page, viewport)
  await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
  return fixtures
}

function rounded(rect: { x: number; y: number; width: number; height: number } | null) {
  if (rect == null) return null
  return {
    x: Math.round(rect.x),
    y: Math.round(rect.y),
    width: Math.round(rect.width),
    height: Math.round(rect.height),
  }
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
    await expect(page.locator('#rating-input')).toBeVisible()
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

  test('reduced motion skips both decorative flights but keeps the winner', async ({ page }) => {
    const winner = 3
    const { offers } = await installFixtures(page, { die: 6, winner })
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await rollOnce(page, { width: 390, height: 844 })

    const workspace = page.getByTestId('roll-workspace')
    await expect(workspace).toHaveAttribute('data-roll-settled-face', String(winner))
    await expect(page.locator('.roll-rate-stage')).toBeVisible()
    expect(await stages(page)).not.toContain('settled')
    expect(await stages(page)).not.toContain('expanding')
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
    await expect(page.locator('#rating-input')).toBeVisible()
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

test.describe('Winning cover stays steady while the original decodes (#6638)', () => {
  for (const viewport of VIEWPORTS) {
    test(`delayed original keeps the medium cover at ${viewport.name}`, async ({ page }) => {
      const winner = 4
      const { offers } = await rollIntoRate(
        page,
        { die: 6, winner, providerCovers: true, originalDelayMs: 1250 },
        viewport,
      )

      const rateArt = page.getByTestId('roll-rate-art')
      const warm = page.getByTestId('roll-rate-warm-cover')
      const original = page.locator('.roll-rate-art-image img')
      await expect(warm).toBeVisible()
      await expect(warm).toHaveAttribute('src', /scale_medium/)
      await expect(original).toHaveAttribute('src', /\/original\//)

      const artBox = rounded(await rateArt.boundingBox())
      expect(artBox).not.toBeNull()
      expect(rounded(await warm.boundingBox())).toEqual(artBox)
      expect(rounded(await original.boundingBox())).toEqual(artBox)

      const warmStyle = await warm.evaluate((element) => {
        const style = getComputedStyle(element)
        return { fit: style.objectFit, position: style.objectPosition }
      })
      expect(warmStyle).toEqual({ fit: 'cover', position: '50% 38%' })
      const originalStyle = await original.evaluate((element) => {
        const style = getComputedStyle(element)
        return { fit: style.objectFit, position: style.objectPosition }
      })
      expect(originalStyle).toEqual({ fit: 'cover', position: '50% 38%' })

      // Controls are usable immediately; they never wait for the artwork.
      await expect(page.locator('#rating-input')).toBeEnabled()
      await expect(page.getByTestId('save-and-continue')).toBeEnabled()
      await page.locator('#rating-input').press('ArrowRight')

      // No spinner may replace the warm cover while the original decodes.
      await expect(page.locator('.roll-rate-art [role="status"]')).toHaveCount(0)
      await expect(warm).toBeVisible()
      await expect(rateArt).toHaveAttribute('data-testid', 'roll-rate-art')
      expect(rounded(await warm.boundingBox())).toEqual(rounded(await rateArt.boundingBox()))

      // Once decoded, the original upgrades through opacity only and the warm
      // layer retires; the shared rectangle never moves.
      await expect(warm).toHaveCount(0, { timeout: 10000 })
      await expect(original).toHaveClass(/opacity-100/)
      expect(rounded(await original.boundingBox())).toEqual(rounded(await rateArt.boundingBox()))
      expect(offers).toHaveLength(1)

      if (viewport.width < 768) {
        // The mobile Rate action stays visible, reachable and clear of the
        // fixed bottom navigation at the narrowest supported width.
        const save = page.getByTestId('save-and-continue')
        const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })
        await expect(save).toBeVisible()
        await expect(mobileNav).toBeVisible()
        await save.evaluate((element) => element.scrollIntoView({ block: 'center' }))
        await expect(save).toBeInViewport()
        const saveBox = await save.boundingBox()
        const navBox = await mobileNav.boundingBox()
        expect(saveBox).not.toBeNull()
        expect(navBox).not.toBeNull()
        expect(saveBox!.y + saveBox!.height).toBeLessThanOrEqual(navBox!.y)
      }
    })
  }

  test('resize and cancel while the original decodes keep the warm cover steady', async ({ page }) => {
    const winner = 4
    await rollIntoRate(
      page,
      { die: 6, winner, providerCovers: true, originalDelayMs: 5000 },
      { width: 1440, height: 900 },
    )

    const rateArt = page.getByTestId('roll-rate-art')
    const warm = page.getByTestId('roll-rate-warm-cover')
    await expect(warm).toBeVisible()
    await expect(warm).toHaveAttribute('src', /scale_medium/)
    const cropBefore = await warm.evaluate((element) => {
      const style = getComputedStyle(element)
      return { fit: style.objectFit, position: style.objectPosition }
    })
    expect(cropBefore).toEqual({ fit: 'cover', position: '50% 38%' })

    // The original request is still held: a viewport change must not clear the
    // warm cover or move it off the shared Rate artwork rectangle.
    await page.setViewportSize({ width: 1024, height: 768 })
    await expect(warm).toBeVisible()
    await expect(page.locator('.roll-rate-art [role="status"]')).toHaveCount(0)
    const resizedArt = rounded(await rateArt.boundingBox())
    expect(resizedArt).not.toBeNull()
    expect(rounded(await warm.boundingBox())).toEqual(resizedArt)
    const cropAfter = await warm.evaluate((element) => {
      const style = getComputedStyle(element)
      return { fit: style.objectFit, position: style.objectPosition }
    })
    expect(cropAfter).toEqual(cropBefore)

    // Cancelling during decode closes Rate and returns to the die without
    // waiting for the held original.
    await page.getByTestId('cancel-roll').click()
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-transition-stage',
      'idle',
      { timeout: 5000 },
    )
    await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
  })

  test('cache-hot original upgrades without waiting on the held request', async ({ page }) => {
    const winner = 2
    const options: FixtureOptions = { die: 6, winner, providerCovers: true }
    await installFixtures(page, options)
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()

    // Warm the exact original while responses are fast, then hold any later
    // original request. A cache-hot Rate must not wait for it.
    await page.evaluate(async (src) => {
      await new Promise<void>((resolve) => {
        const image = new Image()
        image.onload = () => resolve()
        image.onerror = () => resolve()
        image.src = src
      })
    }, providerCoverUrl(winner, 'original'))
    options.originalDelayMs = 5000

    await page.getByTestId('main-die-3d').click()
    await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
    await expect(page.getByTestId('roll-rate-warm-cover')).toHaveCount(0, { timeout: 3000 })
    await expect(page.locator('.roll-rate-art-image img')).toHaveClass(/opacity-100/)
  })

  test('failed original keeps the warm cover instead of blanking', async ({ page, allowExpectedBrowserFailures }) => {
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'Failed to load resource: the server responded with a status of 500',
    })
    await rollIntoRate(
      page,
      { die: 6, winner: 5, providerCovers: true, originalError: true },
      { width: 390, height: 844 },
    )
    const warm = page.getByTestId('roll-rate-warm-cover')
    await expect(warm).toBeVisible()
    await page.waitForTimeout(500)
    await expect(warm).toBeVisible()
    await expect(page.locator('.roll-rate-art [role="status"]')).toHaveCount(0)
    await expect(page.locator('.roll-rate-art-image img')).toHaveClass(/hidden/)
  })

  test('repeated save activation writes once', async ({ page }) => {
    const { rateWrites } = await rollIntoRate(
      page,
      { die: 6, winner: 1, rateDelayMs: 400 },
      { width: 1440, height: 900 },
    )
    const save = page.getByTestId('save-and-continue')
    await save.focus()
    await page.keyboard.press('Enter')
    await page.keyboard.press('Enter')
    await expect.poll(() => rateWrites.length).toBe(1)
    await expect(page.locator('.roll-rate-stage')).toHaveCount(0, { timeout: 10000 })
    expect(rateWrites).toHaveLength(1)
  })

  test('manual exact read issues no random offer even with missing eligibility, identity and cover', async ({
    page,
  }) => {
    const { offers } = await installFixtures(page, {
      die: 6,
      winner: 1,
      emptyEligibility: true,
      missingArt: true,
      manualThread: { id: 31, title: 'Manual Only Comic' },
    })
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('button', { name: 'Pick manually', exact: true }).first()).toBeVisible()

    await page.getByRole('button', { name: 'Pick manually', exact: true }).first().click()
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill('Manual Only Comic')
    await picker.getByRole('option', { name: /Manual Only Comic/ }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()

    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: 'Read in the reader' }).click()
    const panel = page.getByTestId('direct-read-issue-panel')
    await expect(panel).toBeVisible()
    await expect(page.getByTestId('roll-workspace').getByTestId('rating-pillars-grid')).toBeVisible()
    // The exact owned read never enters the random offer lifecycle.
    expect(offers).toHaveLength(0)
  })
})
