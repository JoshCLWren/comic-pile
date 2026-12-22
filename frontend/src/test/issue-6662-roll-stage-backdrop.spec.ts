/**
 * Issue #6662 — static comic-print backdrop on the desktop idle Roll stage.
 *
 * Bounded fixtures only (rollStageFixtures): the same seeded d20 idle stage is
 * screenshot-checked at 1440 and 1920, quieter on phones, kept through a roll
 * (#6936) while the result (Rate) view owns the workspace, and inert to
 * pointers so the die stays the only roll trigger. No owner data is read or
 * written.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

function parseRgb(value: string): [number, number, number] {
  const parts = value.match(/[\d.]+/g)?.slice(0, 3).map(Number) ?? [0, 0, 0]
  return [parts[0] ?? 0, parts[1] ?? 0, parts[2] ?? 0]
}

function contrastRatio(a: string, b: string): number {
  const luminance = (rgb: string) => {
    const [r, g, bl] = parseRgb(rgb).map((channel) => {
      const value = channel / 255
      return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
    })
    return 0.2126 * (r ?? 0) + 0.7152 * (g ?? 0) + 0.0722 * (bl ?? 0)
  }
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05)
}

async function backdropState(page: Page) {
  return page.getByTestId('roll-stage-backdrop').evaluate((element) => {
    const style = getComputedStyle(element)
    return {
      display: style.display,
      pointerEvents: style.pointerEvents,
      position: style.position,
      backgroundImage: style.backgroundImage,
      maskImage: style.maskImage,
      animationName: style.animationName,
      imageCount: element.querySelectorAll('img').length,
    }
  })
}

for (const viewport of [
  { name: '1440', width: 1440, height: 900 },
  { name: '1920', width: 1920, height: 1080 },
]) {
  test(`seeded d20 idle stage shows the inert print backdrop at ${viewport.name}`, async ({ page }, testInfo) => {
    const imageRequests: string[] = []
    page.on('request', (request) => {
      if (request.resourceType() === 'image') imageRequests.push(request.url())
    })
    const selectedDie = { value: 20 }
    await openRollPage(page, viewport, selectedDie)
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Candidates (20)')

    const backdrop = page.getByTestId('roll-stage-backdrop')
    await expect(backdrop).toBeVisible()
    await expect(backdrop).toHaveAttribute('aria-hidden', 'true')
    const state = await backdropState(page)
    expect(state.display).toBe('block')
    expect(state.pointerEvents).toBe('none')
    expect(state.position).toBe('absolute')
    expect(state.animationName).toBe('none')
    expect(state.imageCount).toBe(0)
    // Soft spotlight + halftone dots + ink wash, all gradients.
    expect(state.backgroundImage).toContain('radial-gradient')
    expect(state.backgroundImage).toContain('linear-gradient')
    expect(state.maskImage).toContain('linear-gradient')

    // The backdrop stays inside the stage and adds no horizontal overflow.
    const stageBox = await page.getByTestId('roll-stage').boundingBox()
    const backdropBox = await backdrop.boundingBox()
    expect(backdropBox?.x ?? 0).toBeGreaterThanOrEqual((stageBox?.x ?? 0) - 1)
    expect(backdropBox?.y ?? 0).toBeGreaterThanOrEqual((stageBox?.y ?? 0) - 1)
    expect((backdropBox?.x ?? 0) + (backdropBox?.width ?? 0)).toBeLessThanOrEqual(
      (stageBox?.x ?? 0) + (stageBox?.width ?? 0) + 1,
    )
    const overflow = await page.evaluate(() => document.getElementById('root')?.scrollWidth ?? 0)
    expect(overflow).toBeLessThanOrEqual(viewport.width + 1)

    // Text over the stage keeps AA contrast against the panel surface.
    const contrast = await page.evaluate(() => {
      const stage = document.querySelector('[data-testid="roll-stage"]')!
      const panel = getComputedStyle(document.querySelector('[data-testid="roll-workspace"]')!)
      const titleColor = getComputedStyle(document.querySelector('.roll-dice-caption-title') ?? stage).color
      const hintColor = getComputedStyle(document.querySelector('.roll-dice-hint') ?? stage).color
      return {
        panelBackground: panel.backgroundColor,
        titleColor,
        hintColor,
      }
    })
    expect(contrastRatio(contrast.titleColor, contrast.panelBackground)).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(contrast.hintColor, contrast.panelBackground)).toBeGreaterThanOrEqual(4.5)

    // Controls above the backdrop stay reachable; focus lands on the die.
    await page.getByTestId('roll-candidates-trigger').click()
    await expect(page.getByTestId('roll-candidates-dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('roll-candidates-dialog')).toBeHidden()

    const die = page.locator('#main-die-3d')
    await die.focus()
    await expect(die).toBeFocused()

    await testInfo.attach(`roll-stage-backdrop-${viewport.name}`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    // Pure CSS treatment: the stage loaded no image assets for the backdrop.
    expect(imageRequests.filter((url) => /\.(png|jpe?g|gif|webp|svg)(\?|$)/.test(url))).toEqual([])
  })
}

test('phone idle backdrop is decorative and leaves the die and stage in place', async ({ page }) => {
  await openRollPage(page, { width: 390, height: 844 }, { value: 20 })
  const stage = page.getByTestId('roll-stage')
  const backdrop = page.getByTestId('roll-stage-backdrop')
  const die = page.locator('#main-die-3d')
  await expect(backdrop).toBeVisible()
  await expect(backdrop).toHaveAttribute('aria-hidden', 'true')
  expect(await backdropState(page)).toMatchObject({
    position: 'absolute',
    pointerEvents: 'none',
    animationName: 'none',
    imageCount: 0,
  })
  expect((await backdropState(page)).backgroundImage.match(/radial-gradient/g)).toHaveLength(2)

  await page.setViewportSize({ width: 320, height: 844 })
  await expect(backdrop).toBeVisible()
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320)
  await page.setViewportSize({ width: 390, height: 844 })

  const stageBounds = await stage.boundingBox()
  const dieBounds = await die.boundingBox()
  await backdrop.evaluate((element) => { element.style.display = 'none' })
  expect(await stage.boundingBox()).toEqual(stageBounds)
  expect(await die.boundingBox()).toEqual(dieBounds)
  await backdrop.evaluate((element) => { element.style.removeProperty('display') })

  await die.click()
  await expect(die).toHaveAttribute('aria-busy', 'true')
  // A roll suspends the wall but never blanks the stage around the die (#6936).
  await expect(backdrop).toBeVisible()
})

test('backdrop is present under reduced motion (static treatment)', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const selectedDie = { value: 20 }
  await openRollPage(page, { width: 1440, height: 900 }, selectedDie)
  await expect(page.getByTestId('roll-stage-backdrop')).toBeVisible()
  const state = await backdropState(page)
  expect(state.animationName).toBe('none')
})

test('clicking the die rolls over the kept backdrop and the rating result drops the stage', async ({ page }) => {
  const selectedDie = { value: 20 }
  await openRollPage(page, { width: 1440, height: 900 }, selectedDie)
  const backdrop = page.getByTestId('roll-stage-backdrop')
  await expect(backdrop).toBeVisible()

  // The backdrop is pointer-inert: Playwright's click targets the die itself.
  await page.locator('#main-die-3d').click()
  await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true', { timeout: 5000 })
  // The stage does not blank out while the die rolls (#6936).
  await expect(backdrop).toBeVisible()

  await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', {
    timeout: 15000,
  })
  await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: 15000 })
  // The rating composition owns the workspace, so the stage is gone by then.
  await expect(backdrop).toHaveCount(0)
})
