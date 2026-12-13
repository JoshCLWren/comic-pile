/**
 * #6874: the feedback form floats over the screen it describes.
 *
 * On desktop (the reported 1760x850 and a smaller 1280x720) the panel sits in a
 * corner over a nearly clear backdrop, so most of Roll stays visible. Dragging
 * the header or using the arrow keys moves it to reveal what it covered, every
 * move and every window resize keeps it inside the viewport, and the typed
 * draft survives. Light and Dark both keep the form readable. On a 390px phone
 * it is a short sheet with no horizontal overflow and reachable actions.
 */
import { expect, type Locator, type Page } from '@playwright/test'
import { test } from './fixtures'

const REPORTED_VIEWPORT = { width: 1760, height: 850 }
const SMALL_DESKTOP_VIEWPORT = { width: 1280, height: 720 }
const PHONE_VIEWPORT = { width: 390, height: 844 }
const EDGE_MARGIN = 8

type Box = { x: number; y: number; width: number; height: number }

async function pinAppearance(page: Page, mode: 'dark' | 'light'): Promise<void> {
  await page.context().addInitScript(
    (pinned) => localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: pinned })),
    mode,
  )
}

async function openFeedback(page: Page): Promise<Locator> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await page.locator('main').waitFor({ state: 'visible' })
  // On phones Feedback lives in the More tray, not the desktop sidebar.
  if (page.viewportSize()?.width === PHONE_VIEWPORT.width) {
    await page.getByRole('button', { name: 'More pages' }).click()
  }
  await page.getByRole('button', { name: 'Send feedback' }).click()
  const panel = page.getByTestId('bug-report-modal')
  await expect(panel).toBeVisible()
  // Let the open animation finish so measured boxes are final.
  await panel.evaluate((element) => Promise.all(element.getAnimations().map((animation) => animation.finished)))
  return panel
}

async function box(locator: Locator): Promise<Box> {
  const measured = await locator.boundingBox()
  if (!measured) throw new Error('panel has no box')
  return measured
}

function expectInsideViewport(panel: Box, viewport: { width: number; height: number }): void {
  expect(panel.x).toBeGreaterThanOrEqual(EDGE_MARGIN - 0.5)
  expect(panel.y).toBeGreaterThanOrEqual(EDGE_MARGIN - 0.5)
  expect(panel.x + panel.width).toBeLessThanOrEqual(viewport.width - EDGE_MARGIN + 0.5)
  expect(panel.y + panel.height).toBeLessThanOrEqual(viewport.height - EDGE_MARGIN + 0.5)
}

/** Whether the panel is the topmost element at a viewport point. */
async function panelCovers(page: Page, x: number, y: number): Promise<boolean> {
  return page.evaluate(
    ([px, py]) => Boolean(document.elementFromPoint(px, py)?.closest('[data-testid="bug-report-modal"]')),
    [x, y] as const,
  )
}

async function drag(page: Page, handle: Locator, dx: number, dy: number): Promise<void> {
  const start = await box(handle)
  // Grab the header's empty middle, away from the grip and close buttons.
  const fromX = start.x + start.width / 2
  const fromY = start.y + start.height / 2
  await page.mouse.move(fromX, fromY)
  await page.mouse.down()
  await page.mouse.move(fromX + dx / 2, fromY + dy / 2, { steps: 4 })
  await page.mouse.move(fromX + dx, fromY + dy, { steps: 4 })
  await page.mouse.up()
}

for (const viewport of [REPORTED_VIEWPORT, SMALL_DESKTOP_VIEWPORT]) {
  test(`at ${viewport.width}x${viewport.height} the panel floats, moves and keeps the draft`, async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinAppearance(page, 'dark')
    await page.setViewportSize(viewport)
    const panel = await openFeedback(page)

    const opened = await box(panel)
    expectInsideViewport(opened, viewport)
    // A compact corner panel leaves most of the screen to inspect.
    expect(opened.width * opened.height).toBeLessThan(viewport.width * viewport.height * 0.35)
    expect(await panelCovers(page, viewport.width / 4, viewport.height / 2)).toBe(false)

    await panel.getByLabel('Title').fill('Cover hides the series title')
    await panel.getByLabel('Description').fill('On Roll the cover sits over the title text.')

    // Pointer: move the panel left so the spot it covered is uncovered.
    const coveredX = opened.x + opened.width / 2
    const coveredY = opened.y + opened.height / 2
    expect(await panelCovers(page, coveredX, coveredY)).toBe(true)
    await drag(page, panel.getByTestId('modal-drag-handle'), -(opened.width + 80), 0)
    const dragged = await box(panel)
    expect(dragged.x).toBeLessThan(opened.x - opened.width)
    expect(await panelCovers(page, coveredX, coveredY)).toBe(false)
    expectInsideViewport(dragged, viewport)

    // Pointer: an overshoot stops at the viewport edge.
    await drag(page, panel.getByTestId('modal-drag-handle'), -viewport.width * 2, -viewport.height * 2)
    expectInsideViewport(await box(panel), viewport)

    // Keyboard: the grip moves the panel and Home puts it back.
    const grip = panel.getByRole('button', { name: 'Move panel' })
    await grip.focus()
    const beforeKeys = await box(panel)
    await page.keyboard.press('Shift+ArrowRight')
    await page.keyboard.press('ArrowDown')
    const afterKeys = await box(panel)
    expect(afterKeys.x).toBeCloseTo(beforeKeys.x + 64, 0)
    expect(afterKeys.y).toBeCloseTo(beforeKeys.y + 16, 0)
    await page.keyboard.press('Home')
    const home = await box(panel)
    expect(home.x).toBeCloseTo(opened.x, 0)
    expect(home.y).toBeCloseTo(opened.y, 0)

    // A smaller window pulls a moved panel back inside.
    await drag(page, panel.getByTestId('modal-drag-handle'), 0, -(opened.y - EDGE_MARGIN))
    const shrunk = { width: viewport.width - 200, height: viewport.height - 160 }
    await page.setViewportSize(shrunk)
    await expect.poll(async () => {
      const current = await box(panel)
      return current.x + current.width <= shrunk.width - EDGE_MARGIN + 0.5
        && current.y + current.height <= shrunk.height - EDGE_MARGIN + 0.5
    }).toBe(true)

    // Nothing above submitted, closed or reset the draft.
    await expect(panel).toBeVisible()
    await expect(panel.getByLabel('Title')).toHaveValue('Cover hides the series title')
    await expect(panel.getByLabel('Description')).toHaveValue('On Roll the cover sits over the title text.')

    // Escape still closes it.
    await page.keyboard.press('Escape')
    await expect(panel).toBeHidden()
  })
}

test('growing the description at the top edge keeps the header accessible', async ({
  authenticatedWithThreadsPage: page,
}) => {
  await page.setViewportSize(REPORTED_VIEWPORT)
  const panel = await openFeedback(page)
  const description = panel.getByLabel('Description')
  await description.fill('Keep this text while resizing.')
  const grip = panel.getByRole('button', { name: 'Move panel' })
  await grip.focus()
  const steps = Math.ceil(REPORTED_VIEWPORT.height / 64)
  for (let step = 0; step < steps; step++) await page.keyboard.press('Shift+ArrowUp')
  await expect.poll(async () => (await box(panel)).y).toBeCloseTo(EDGE_MARGIN, 0)

  // Grow the actual resize-y textarea, without resizing the browser window.
  const field = await box(description)
  const x = field.x + field.width - 5
  const y = field.y + field.height - 5
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x, y + 170, { steps: 10 })
  await page.mouse.up()
  await expect.poll(async () => (await box(description)).height).toBeGreaterThan(field.height + 100)
  await expect.poll(async () => (await box(panel)).y).toBeGreaterThanOrEqual(EDGE_MARGIN - 0.5)
  expectInsideViewport(await box(panel), REPORTED_VIEWPORT)
  await expect(panel.getByRole('button', { name: 'Close modal' })).toBeInViewport({ ratio: 1 })
  await expect(description).toHaveValue('Keep this text while resizing.')
})

for (const mode of ['dark', 'light'] as const) {
  test(`the panel stays readable and usable in ${mode} mode`, async ({ authenticatedWithThreadsPage }) => {
    const page = authenticatedWithThreadsPage
    await pinAppearance(page, mode)
    await page.setViewportSize(SMALL_DESKTOP_VIEWPORT)
    const panel = await openFeedback(page)

    const surface = await panel.evaluate((element) => {
      const style = getComputedStyle(element)
      return { background: style.backgroundColor, blur: style.backdropFilter }
    })
    // Subtly translucent and blurred, never a clear or solid sheet.
    expect(surface.blur).toContain('blur')
    expect(surface.background).toMatch(/color\(srgb [\d. ]+\/ 0\.9\)|rgba\([\d, ]+0\.9\)/)

    await panel.getByLabel('Title').fill('Readable')
    await panel.getByLabel('Description').fill('Readable text')
    await expect(panel.getByRole('button', { name: 'Submit Report' })).toBeEnabled()
  })
}

test('on a phone the panel is a short sheet with reachable actions', async ({ authenticatedWithThreadsPage }) => {
  const page = authenticatedWithThreadsPage
  await pinAppearance(page, 'dark')
  await page.setViewportSize(PHONE_VIEWPORT)
  const panel = await openFeedback(page)

  await expect(panel.getByRole('button', { name: 'Move panel' })).toHaveCount(0)
  const sheet = await box(panel)
  expect(sheet.x).toBeGreaterThanOrEqual(0)
  expect(sheet.x + sheet.width).toBeLessThanOrEqual(PHONE_VIEWPORT.width)
  // Part of the screen above the sheet stays visible.
  expect(sheet.y).toBeGreaterThan(PHONE_VIEWPORT.height * 0.2)
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(PHONE_VIEWPORT.width)

  await panel.getByLabel('Title').fill('Phone report')
  await panel.getByLabel('Description').fill('Phone description')
  const submit = panel.getByRole('button', { name: 'Submit Report' })
  await submit.scrollIntoViewIfNeeded()
  await expect(submit).toBeInViewport()
  await expect(submit).toBeEnabled()
  await panel.getByRole('button', { name: 'Close modal' }).click()
  await expect(page.getByRole('button', { name: 'Send feedback' })).toBeFocused()
})
