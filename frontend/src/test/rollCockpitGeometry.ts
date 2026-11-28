/**
 * Shared rendered-geometry contract for the mobile Roll cockpit (issue #6027).
 *
 * The Night Shift browser spec and the rendered UI audit that normal PR CI
 * executes both call these assertions. Keeping the measurement in one module
 * means the CI gate observes the exact-head geometry instead of a second copy
 * that can drift away from the spec.
 */
import { expect, type Page } from '@playwright/test'

export interface RollCockpitViewport {
  width: number
  height: number
}

/**
 * Assert that a populated phone Roll state keeps the full active cover, its
 * identity, every primary control and the bottom navigation inside the usable
 * viewport, with no page overflow and no clipped or undersized touch targets.
 *
 * Args:
 *   page: authenticated browser page already showing the Roll route.
 *   viewport: the CSS viewport currently applied to `page`.
 */
export async function assertRollCockpitGeometry(
  page: Page,
  { width, height }: RollCockpitViewport,
): Promise<void> {
  const gallery = page.getByTestId('roll-mobile-gallery')
  const active = gallery.locator('.roll-cover-center')
  const identity = gallery.getByTestId('roll-gallery-title')
  const nav = page.getByRole('navigation', { name: 'Mobile navigation' })
  const die = page.locator('#main-die-3d')
  const pick = page.getByRole('button', { name: 'Pick manually' })
  const shuffle = page.getByRole('button', { name: 'Shuffle queue' })
  const overflow = page.getByLabel('More Roll actions')

  await expect.poll(async () => {
    const [cover, bottom, ...controls] = await Promise.all([
      active.boundingBox(), nav.boundingBox(), identity.boundingBox(), die.boundingBox(),
      pick.boundingBox(), shuffle.boundingBox(), overflow.boundingBox(),
    ])
    if (!cover || !bottom || controls.some((box) => !box)) return false
    const scroll = await page.evaluate(() => ({
      width: document.documentElement.scrollWidth,
      height: document.documentElement.scrollHeight,
    }))
    return scroll.width <= width + 1 && scroll.height <= height + 1
      && [cover, ...controls].every((box) => box != null && box.x >= -1 && box.y >= -1
        && box.x + box.width <= width + 1 && box.y + box.height <= bottom.y + 1)
      && Math.abs(cover.height / cover.width - 1.5) < 0.03
      && controls.slice(1).every((box) => box != null && box.height >= 44 && box.width >= 44
        && cover.width * cover.height > box.width * box.height)
  }).toBe(true)
  await expect(identity).not.toBeEmpty()
}
