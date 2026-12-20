/**
 * Issue #6638 (with #6031) — the winning cover stays steady from the projected
 * die face into Rate while the full-size original decodes.
 *
 * These specs hold the original and hero responses deterministically, then
 * assert what the browser actually painted: complete images with intrinsic
 * dimensions and positive opacity at one unchanged destination rectangle and
 * crop. No owner data or external service is used.
 *
 * Since #7163 the die face and the Rate warm layer use the hero size
 * (`scale_large`), with the medium size as the fallback when the hero fails.
 */
import { expect, type Locator, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures, providerCoverUrl, VIEWPORTS, type FixtureOptions } from './rollTransitionFixtures'
import { chooseRollMoreAction } from './rollMoreActions'

function rounded(rect: { x: number; y: number; width: number; height: number } | null) {
  if (rect == null) return null
  return {
    x: Math.round(rect.x),
    y: Math.round(rect.y),
    width: Math.round(rect.width),
    height: Math.round(rect.height),
  }
}

function deferred() {
  let resolve!: () => void
  const promise = new Promise<void>((settle) => { resolve = settle })
  return { promise, resolve }
}

/** What the browser actually painted, not just what the DOM claims exists. */
async function paintedState(locator: Locator) {
  return locator.evaluate((element) => {
    // SAFETY: the locator targets a rendered <img> cover layer.
    const image = element as HTMLImageElement
    const style = getComputedStyle(image)
    return {
      complete: image.complete,
      naturalWidth: image.naturalWidth,
      opacity: Number(style.opacity),
      fit: style.objectFit,
      position: style.objectPosition,
    }
  })
}

/** Install fixtures, roll, and wait for the canonical Rate workspace. */
async function rollIntoRate(
  page: Page,
  options: FixtureOptions,
  viewport?: { width: number; height: number },
): Promise<{ offers: Array<{ thread_id: number; result: number }>; rateWrites: string[] }> {
  const fixtures = await installFixtures(page, options)
  if (viewport) await page.setViewportSize(viewport)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
  return fixtures
}

test('rolls once when the lazy artwork swaps during the first mobile press', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 6, winner: 1 })
  await page.setViewportSize({ width: 390, height: 844 })
  const renderer = deferred()
  await page.route(/\/(?:assets\/Dice3D-[^/]+\.js|src\/components\/Dice3D\.tsx)(?:\?.*)?$/, async (route) => {
    await renderer.promise
    await route.continue()
  })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const die = page.getByTestId('main-die-3d')
  const loadingRenderer = page.getByTestId('lazy-dice-fallback')
  try {
    await expect(loadingRenderer).toBeVisible()
    await expect(die).toBeEnabled()
    const box = await die.boundingBox()
    if (!box) throw new Error('Missing the mobile die button')
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    await page.mouse.down()
    try {
      renderer.resolve()
      await expect(loadingRenderer).toHaveCount(0)
    } finally {
      await page.mouse.up()
    }
    await expect.poll(() => offers.length).toBe(1)
    await expect(page.locator('.roll-rate-stage')).toBeVisible()
    expect(offers).toHaveLength(1)
  } finally {
    renderer.resolve()
  }
})

test.describe('Winning cover stays steady while the original decodes (#6638)', () => {
  for (const viewport of VIEWPORTS) {
    test(`held original keeps the hero cover at ${viewport.name}`, async ({ page }) => {
      const winner = 4
      const originalGate = deferred()
      const { offers } = await rollIntoRate(
        page,
        { die: 6, winner, providerCovers: true, originalGate: originalGate.promise },
        viewport,
      )

      const rateArt = page.getByTestId('roll-rate-art')
      const warm = page.getByTestId('roll-rate-warm-cover')
      const original = page.locator('.roll-rate-art-image img')
      await expect(warm).toBeVisible()
      await expect(warm).toHaveAttribute('src', /scale_large/)
      await expect(original).toHaveAttribute('src', /\/original\//)

      const initialBox = rounded(await warm.boundingBox())
      expect(initialBox).not.toBeNull()
      expect(rounded(await rateArt.boundingBox())).toEqual(initialBox)
      expect(rounded(await original.boundingBox())).toEqual(initialBox)

      const warmState = await paintedState(warm)
      expect(warmState.complete).toBe(true)
      expect(warmState.naturalWidth).toBeGreaterThan(0)
      expect(warmState.opacity).toBeGreaterThan(0)
      expect(warmState.fit).toBe('cover')
      expect(warmState.position).toBe('50% 38%')
      const originalState = await paintedState(original)
      expect(originalState.fit).toBe('cover')
      expect(originalState.position).toBe('50% 38%')

      // Controls are usable immediately; they never wait for the artwork.
      await expect(page.locator('#rating-input')).toBeEnabled()
      await expect(page.getByTestId('save-and-continue')).toBeEnabled()
      await page.locator('#rating-input').press('ArrowRight')

      // No spinner may replace the warm cover while the original is held.
      await expect(page.locator('.roll-rate-art [role="status"]')).toHaveCount(0)
      await expect(warm).toBeVisible()
      const heldState = await paintedState(warm)
      expect(heldState.complete).toBe(true)
      expect(heldState.naturalWidth).toBeGreaterThan(0)
      expect(heldState.opacity).toBeGreaterThan(0)
      // The interaction may scroll a small viewport; the artwork and its
      // destination still agree, and the destination kept its exact size.
      const artBox = rounded(await rateArt.boundingBox())
      expect(artBox).not.toBeNull()
      expect(rounded(await warm.boundingBox())).toEqual(artBox)
      expect({ width: artBox!.width, height: artBox!.height })
        .toEqual({ width: initialBox!.width, height: initialBox!.height })

      originalGate.resolve()

      // Once decoded, the original upgrades through opacity only and the warm
      // layer retires; the shared rectangle and crop never move.
      await expect(warm).toHaveCount(0, { timeout: 10000 })
      await expect(original).toHaveClass(/opacity-100/)
      expect(rounded(await rateArt.boundingBox())).toEqual(artBox)
      expect(rounded(await original.boundingBox())).toEqual(artBox)
      const finalState = await paintedState(original)
      expect(finalState.position).toBe('50% 38%')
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
    const originalGate = deferred()
    await rollIntoRate(
      page,
      { die: 6, winner, providerCovers: true, originalGate: originalGate.promise },
      { width: 1440, height: 900 },
    )

    const rateArt = page.getByTestId('roll-rate-art')
    const warm = page.getByTestId('roll-rate-warm-cover')
    await expect(warm).toBeVisible()
    await expect(warm).toHaveAttribute('src', /scale_large/)
    const before = await paintedState(warm)
    expect(before.complete).toBe(true)
    expect(before.naturalWidth).toBeGreaterThan(0)
    expect(before.opacity).toBeGreaterThan(0)
    expect({ fit: before.fit, position: before.position }).toEqual({ fit: 'cover', position: '50% 38%' })

    // The original request is still held: a viewport change must not clear the
    // warm cover or move it off the shared Rate artwork rectangle.
    await page.setViewportSize({ width: 1024, height: 768 })
    await expect(warm).toBeVisible()
    await expect(page.locator('.roll-rate-art [role="status"]')).toHaveCount(0)
    const resizedArt = rounded(await rateArt.boundingBox())
    expect(resizedArt).not.toBeNull()
    expect(rounded(await warm.boundingBox())).toEqual(resizedArt)
    const after = await paintedState(warm)
    expect(after.complete).toBe(true)
    expect(after.naturalWidth).toBeGreaterThan(0)
    expect(after.opacity).toBeGreaterThan(0)
    expect({ fit: after.fit, position: after.position }).toEqual({ fit: before.fit, position: before.position })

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

  test('independently delayed hero upgrades the warm cover in place', async ({ page }) => {
    const winner = 4
    const heroGate = deferred()
    const originalGate = deferred()
    const heroUrl = providerCoverUrl(winner, 'scale_large')
    const heroRequests: string[] = []
    page.on('request', (request) => {
      if (request.url() === heroUrl) heroRequests.push(request.url())
    })
    await rollIntoRate(
      page,
      {
        die: 6,
        winner,
        providerCovers: true,
        heroGate: heroGate.promise,
        originalGate: originalGate.promise,
      },
      { width: 1440, height: 900 },
    )

    const rateArt = page.getByTestId('roll-rate-art')
    const warm = page.getByTestId('roll-rate-warm-cover')
    // A hero URL is only a request: the winner's medium cover stands in.
    await expect(warm).toBeVisible()
    await expect(warm).toHaveAttribute('src', providerCoverUrl(winner, 'scale_medium'))
    const artBox = rounded(await rateArt.boundingBox())
    expect(artBox).not.toBeNull()
    expect(rounded(await warm.boundingBox())).toEqual(artBox)
    const painted = await paintedState(warm)
    expect(painted.complete).toBe(true)
    expect(painted.naturalWidth).toBeGreaterThan(0)
    expect(painted.opacity).toBeGreaterThan(0)
    // One shared hero load serves the die face stand-in and the Rate upgrade.
    expect(heroRequests).toEqual([heroUrl])

    heroGate.resolve()
    await expect(warm).toHaveAttribute('src', heroUrl)
    await expect(warm).toBeVisible()
    expect(rounded(await warm.boundingBox())).toEqual(artBox)
    const upgraded = await paintedState(warm)
    expect(upgraded.complete).toBe(true)
    expect(upgraded.naturalWidth).toBeGreaterThan(0)
    expect(upgraded.position).toBe('50% 38%')

    originalGate.resolve()
    await expect(warm).toHaveCount(0, { timeout: 10000 })
  })

  test('failed hero keeps the painted medium fallback while the original decodes', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'Failed to load resource: the server responded with a status of 500',
    })
    const originalGate = deferred()
    await rollIntoRate(
      page,
      { die: 6, winner: 5, providerCovers: true, heroError: true, originalGate: originalGate.promise },
      { width: 390, height: 844 },
    )
    const warm = page.getByTestId('roll-rate-warm-cover')
    // The die face retries the failed hero once with the medium size (#7163).
    await expect(warm).toBeVisible()
    await expect(warm).toHaveAttribute('src', /scale_medium/)
    const painted = await paintedState(warm)
    expect(painted.complete).toBe(true)
    expect(painted.naturalWidth).toBeGreaterThan(0)
    expect(painted.opacity).toBeGreaterThan(0)

    originalGate.resolve()
    await expect(warm).toHaveCount(0, { timeout: 10000 })
  })

  test('rejected original decode keeps the warm cover', async ({ page }) => {
    await rollIntoRate(
      page,
      { die: 6, winner: 3, providerCovers: true, decodeRejectOriginal: true },
      { width: 1440, height: 900 },
    )
    const warm = page.getByTestId('roll-rate-warm-cover')
    await expect(warm).toBeVisible()
    await expect(warm).toHaveAttribute('src', /scale_large/)
    const painted = await paintedState(warm)
    expect(painted.complete).toBe(true)
    expect(painted.naturalWidth).toBeGreaterThan(0)
    expect(painted.opacity).toBeGreaterThan(0)

    // The original's decode rejects: it cannot paint, so the warm art stays.
    await page.waitForTimeout(500)
    await expect(warm).toBeVisible()
    await expect(warm).toHaveAttribute('src', /scale_large/)
    await expect(page.locator('.roll-rate-art [role="status"]')).toHaveCount(0)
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
    await chooseRollMoreAction(page, 'Pick manually')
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
