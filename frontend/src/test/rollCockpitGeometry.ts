/**
 * Shared rendered-geometry contract for the Roll cockpit (issue #6027).
 *
 * The Night Shift browser spec and the rendered UI audit that normal PR CI
 * executes both call these assertions. Keeping the measurement in one module
 * means the CI gate observes the exact-head geometry instead of a second copy
 * that can drift away from the spec.
 */
import { readFileSync } from 'node:fs'
import { expect, type Page } from '@playwright/test'

export interface RollCockpitViewport {
  width: number
  height: number
}

export interface AppScrollDimensions {
  width: number
  height: number
  clientWidth: number
  clientHeight: number
}

/** Read the real application scroller, not the overflow-hidden document shell. */
export async function readAppScrollDimensions(page: Page): Promise<AppScrollDimensions> {
  return page.evaluate(() => {
    const root = document.getElementById('root')
    const scroller = root ?? document.documentElement
    return {
      width: Math.max(scroller.scrollWidth, document.documentElement.scrollWidth),
      height: Math.max(scroller.scrollHeight, document.documentElement.scrollHeight),
      clientWidth: scroller.clientWidth || window.innerWidth,
      clientHeight: scroller.clientHeight || window.innerHeight,
    }
  })
}

/** True when the real application scroller has no page-level overflow. */
export function appScrollFitsViewport(
  scroll: AppScrollDimensions,
  { width, height }: RollCockpitViewport,
): boolean {
  return scroll.width <= width + 1
    && scroll.height <= Math.min(height, scroll.clientHeight) + 1
}

interface SyntheticSafeArea {
  top: number
  bottom: number
}

type PullRequestEventPayload = {
  pull_request?: { head?: { sha?: string } }
}

/**
 * Resolve the exact reviewed commit, never the pull_request merge commit that
 * `GITHUB_SHA` names on GitHub Actions. A wrapper may supply the head directly;
 * otherwise read it from the GitHub event payload.
 *
 * Returns:
 *   The exact head SHA, or `local` outside a CI event.
 */
export function resolveExactHeadSha(): string {
  const explicit = process.env.PR_HEAD_SHA ?? process.env.FACTORY_EXACT_HEAD_SHA
  if (explicit) return explicit
  const eventPath = process.env.GITHUB_EVENT_PATH
  if (eventPath) {
    try {
      // SAFETY: GitHub serializes every event payload as a JSON object; only
      // optional chain reads are used, so any other shape yields no head sha.
      const payload = JSON.parse(readFileSync(eventPath, 'utf8')) as PullRequestEventPayload
      const head = payload.pull_request?.head?.sha
      if (head) return head
    } catch {
      // Event payloads are absent for local runs; fall back to the local label.
    }
  }
  return process.env.GITHUB_SHA ?? 'local'
}

/**
 * Emulate an iOS safe-area inset without adding test hooks to shipped CSS.
 * The injected rules mirror the shell's real padding calculations for the
 * duration of one browser test.
 *
 * Args:
 *   page: authenticated browser page already showing the app shell.
 *   inset: synthetic top/bottom inset in CSS pixels.
 *
 * Returns:
 *   An async disposer that removes the injected style tag.
 */
export async function installSyntheticSafeArea(
  page: Page,
  { top, bottom }: SyntheticSafeArea,
): Promise<() => Promise<void>> {
  const style = await page.addStyleTag({
    content: `@media (max-width: 767px) {
      [data-app-shell-ready][data-roll-shell] > main {
        padding-top: ${top}px !important;
        padding-bottom: calc(var(--mobile-nav-height) + 0.5rem + ${bottom}px) !important;
      }
      .nav-container { padding-bottom: ${bottom}px !important; }
    }`,
  })
  return async () => {
    await style.evaluate((node) => node.parentNode?.removeChild(node))
  }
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
  const mode = page.getByTestId('reading-mode-control')
  const pick = page.getByRole('button', { name: 'Pick manually' })
  const shuffle = page.getByRole('button', { name: 'Shuffle queue' })
  const overflow = page.getByLabel('More Roll actions')

  await expect.poll(async () => {
    const [cover, bottom, identityBox, modeBox, dieBox, pickBox, shuffleBox, overflowBox] = await Promise.all([
      active.boundingBox(), nav.boundingBox(), identity.boundingBox(), mode.boundingBox(), die.boundingBox(),
      pick.boundingBox(), shuffle.boundingBox(), overflow.boundingBox(),
    ])
    const actionBoxes = [dieBox, pickBox, shuffleBox, overflowBox]
    if (!cover || !bottom || !identityBox || !modeBox || actionBoxes.some((box) => !box)) return false
    const scroll = await readAppScrollDimensions(page)
    return appScrollFitsViewport(scroll, { width, height })
      && [cover, identityBox, modeBox, ...actionBoxes].every((box) => box != null && box.x >= -1 && box.y >= -1
        && box.x + box.width <= width + 1 && box.y + box.height <= bottom.y + 1)
      && Math.abs(cover.height / cover.width - 1.5) < 0.03
      && actionBoxes.every((box) => box != null && box.height >= 44 && box.width >= 44
        && cover.width * cover.height > box.width * box.height)
      && cover.width * cover.height > identityBox.width * identityBox.height
      && modeBox != null && cover.width * cover.height > modeBox.width * modeBox.height
  }).toBe(true)
  await expect(identity).not.toBeEmpty()
}

/**
 * Assert that a populated tablet/desktop Roll board renders every mapped face
 * inside the viewport with the canonical cover proportions and reachable
 * primary controls. Natural vertical scrolling is permitted on these wider
 * boards; horizontal containment is not.
 *
 * Args:
 *   page: authenticated browser page already showing the Roll route.
 *   viewport: the CSS viewport currently applied to `page`.
 */
export async function assertPopulatedCoverBoardGeometry(
  page: Page,
  { width }: RollCockpitViewport,
): Promise<void> {
  const board = page.getByTestId('roll-cover-board')
  const covers = board.locator('[data-testid="roll-pool-cover"]')
  const die = page.locator('#main-die-3d')
  const roll = page.getByRole('button', { name: 'Roll the dice' })
  const pick = page.getByRole('button', { name: 'Pick manually' })

  await expect(board).toBeVisible()
  expect(await covers.count()).toBeGreaterThanOrEqual(5)
  await expect(die).toBeVisible()
  await expect(roll).toBeVisible()
  await expect(pick).toBeVisible()

  await expect.poll(async () => {
    const coverBoxes = await covers.evaluateAll((nodes) => nodes.map((node) => {
      const rect = node.getBoundingClientRect()
      return { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
    }))
    const [dieBox, rollBox, pickBox, scroll] = await Promise.all([
      die.boundingBox(), roll.boundingBox(), pick.boundingBox(),
      readAppScrollDimensions(page),
    ])
    return coverBoxes.length >= 5
      && coverBoxes.every((box) => box.width > 0 && box.height > 0
        && Math.abs(box.height / box.width - 1.5) < 0.03
        && box.x >= -1 && box.x + box.width <= width + 1)
      && [dieBox, rollBox, pickBox].every((box) => box != null
        && box.x >= -1 && box.x + box.width <= width + 1 && box.y >= -1)
      && scroll.width <= width + 1
  }).toBe(true)
}
