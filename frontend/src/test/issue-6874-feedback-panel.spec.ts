/**
 * Issue #6874: the feedback panel stays compact, translucent and movable.
 *
 * The bug-report dialog is an inspection surface: the page that prompted the
 * report must remain identifiable, the panel must move without losing the
 * draft, and it must never be stranded outside the viewport. These checks run
 * in Chromium at the reported 1760x850 desktop size, a smaller desktop size and
 * the 390px phone width, in both resolved themes. Submission is intercepted so
 * the receipt/error contract is exercised without creating a real GitHub issue.
 */
import { expect, type Locator, type Page } from '@playwright/test'
import { test } from './fixtures'

const REPORTED_DESKTOP = { width: 1760, height: 850 }
const SMALL_DESKTOP = { width: 1024, height: 700 }
const PHONE = { width: 390, height: 844 }
const SHORT_PHONE = { width: 390, height: 600 }

type Box = { x: number; y: number; width: number; height: number }

async function pinAppearance(page: Page, mode: 'light' | 'dark'): Promise<void> {
  await page.addInitScript((resolvedMode: string) => {
    localStorage.setItem(
      'comic-pile-appearance:v1',
      JSON.stringify({ version: 1, mode: resolvedMode }),
    )
  }, mode)
  await page.reload({ waitUntil: 'domcontentloaded' })
  await page.locator('main').waitFor({ state: 'visible' })
}

async function openFeedback(page: Page): Promise<Locator> {
  // Below md the feedback entry lives inside the mobile More menu. Branch on the
  // viewport, not on an instant visibility probe: the sidebar entry only appears
  // once the session has finished restoring.
  const viewport = page.viewportSize()
  if (viewport && viewport.width < 768) {
    await page.getByRole('button', { name: 'More pages' }).click()
  }
  await page.getByRole('button', { name: 'Send feedback' }).first().click()
  const dialog = page.getByTestId('bug-report-modal')
  await expect(dialog).toBeVisible()
  return dialog
}

async function panelBox(dialog: Locator): Promise<Box> {
  const box = await dialog.boundingBox()
  expect(box, 'the feedback panel must have a layout box').not.toBeNull()
  if (!box) throw new Error('the feedback panel has no layout box')
  return box
}

async function expectInsideViewport(
  dialog: Locator,
  viewport: { width: number; height: number },
  tolerance = 1,
): Promise<void> {
  const box = await panelBox(dialog)
  expect(box.x).toBeGreaterThanOrEqual(-tolerance)
  expect(box.y).toBeGreaterThanOrEqual(-tolerance)
  expect(box.x + box.width).toBeLessThanOrEqual(viewport.width + tolerance)
  expect(box.y + box.height).toBeLessThanOrEqual(viewport.height + tolerance)
}

/** Resolve any CSS color serialization Chromium produces for the alpha channel. */
function colorAlpha(color: string): number {
  const rgba = color.match(/^rgba?\(([^)]+)\)/)
  if (rgba) {
    const parts = rgba[1].split(/[,\s/]+/).filter(Boolean)
    return parts.length >= 4 ? Number(parts[3]) : 1
  }
  const modern = color.match(/\/\s*([\d.]+)(%?)\s*\)/)
  if (!modern) return 1
  return modern[2] === '%' ? Number(modern[1]) / 100 : Number(modern[1])
}

async function backgroundAlpha(locator: Locator): Promise<number> {
  const color = await locator.evaluate((element) => getComputedStyle(element).backgroundColor)
  return colorAlpha(color)
}

function parseRgb(color: string): [number, number, number] {
  const channels = color.match(/[\d.]+/g)?.slice(0, 3).map(Number) ?? []
  return [channels[0] ?? 0, channels[1] ?? 0, channels[2] ?? 0]
}

/** WCAG relative-luminance contrast between two opaque colors. */
function contrastRatio(foreground: string, background: string): number {
  const luminance = ([red, green, blue]: [number, number, number]) => {
    const linear = [red, green, blue].map((channel) => {
      const value = channel / 255
      return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
    })
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
  }
  const foregroundLuminance = luminance(parseRgb(foreground))
  const backgroundLuminance = luminance(parseRgb(background))
  const light = Math.max(foregroundLuminance, backgroundLuminance)
  const dark = Math.min(foregroundLuminance, backgroundLuminance)
  return (light + 0.05) / (dark + 0.05)
}

test('moves by pointer and keyboard without losing the draft, and stays inside the viewport', async ({
  authenticatedWithThreadsPage,
}) => {
  const page = authenticatedWithThreadsPage
  await page.setViewportSize(REPORTED_DESKTOP)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await page.locator('main').waitFor({ state: 'visible' })

  const dialog = await openFeedback(page)
  const backdrop = page.locator('[data-overlay-root="true"] > div > [aria-hidden="true"]').last()
  expect(await backgroundAlpha(backdrop)).toBeGreaterThan(0)
  expect(await backgroundAlpha(backdrop)).toBeLessThan(0.5)
  const panelAlpha = await backgroundAlpha(dialog)
  expect(panelAlpha).toBeGreaterThan(0.8)
  expect(panelAlpha).toBeLessThan(1)
  const blur = await dialog.evaluate((element) => getComputedStyle(element).backdropFilter)
  expect(blur).toContain('blur')
  await expectInsideViewport(dialog, REPORTED_DESKTOP)

  await dialog.getByLabel('Title').fill('Draft survives the move')
  await dialog.getByLabel('Description').fill('Visible evidence underneath stays readable.')
  // The radio input is visually replaced by its label, so the reader clicks the label.
  await dialog.getByText('Feature request', { exact: true }).click()

  // The backdrop only keeps the page inert: clicking the visible page behind
  // the panel (#6874) must not discard the draft. Escape/Close still close it.
  await page.mouse.click(REPORTED_DESKTOP.width / 4, REPORTED_DESKTOP.height / 2)
  await expect(dialog.getByLabel('Title')).toHaveValue('Draft survives the move')
  await expect(dialog.getByLabel('Description')).toHaveValue('Visible evidence underneath stays readable.')

  const before = await panelBox(dialog)
  const handle = dialog.getByTestId('feedback-panel-handle')
  const handleBox = await handle.boundingBox()
  if (!handleBox) throw new Error('the move handle has no layout box')
  await page.mouse.move(handleBox.x + handleBox.width / 2, handleBox.y + handleBox.height / 2)
  await page.mouse.down()
  await page.mouse.move(handleBox.x + 400, handleBox.y + 160, { steps: 8 })
  await page.mouse.up()

  const after = await panelBox(dialog)
  expect(after.x).toBeGreaterThan(before.x + 100)
  expect(after.y).toBeGreaterThan(before.y + 50)
  await expectInsideViewport(dialog, REPORTED_DESKTOP)
  await expect(dialog.getByLabel('Title')).toHaveValue('Draft survives the move')
  await expect(dialog.getByLabel('Description')).toHaveValue(
    'Visible evidence underneath stays readable.',
  )
  await expect(dialog.getByRole('radio', { name: 'Feature request' })).toBeChecked()

  // The point the panel used to cover is no longer owned by the dialog.
  const revealed = await page.evaluate(
    ({ x, y }) => !document.elementFromPoint(x, y)?.closest('[data-testid="bug-report-modal"]'),
    { x: before.x + before.width / 2, y: before.y + before.height / 2 },
  )
  expect(revealed).toBe(true)

  // Arrow keys reposition; Home returns to the default place; the reset control
  // is an explicit pointer/touch equivalent of Home.
  await handle.focus()
  await page.keyboard.press('ArrowLeft')
  const afterKey = await panelBox(dialog)
  expect(afterKey.x).toBeLessThan(after.x)
  await expect(dialog.getByRole('button', { name: 'Reset feedback panel position' })).toBeVisible()
  await page.keyboard.press('Home')
  await expect(dialog.getByRole('button', { name: 'Reset feedback panel position' })).toHaveCount(0)
  await expect.poll(async () => Math.round((await panelBox(dialog)).x)).toBe(Math.round(before.x))

  // A smaller desktop viewport must pull the panel back inside its bounds.
  await page.setViewportSize(SMALL_DESKTOP)
  await expect
    .poll(async () => {
      const box = await panelBox(dialog)
      return box.x + box.width <= SMALL_DESKTOP.width + 1 && box.y + box.height <= SMALL_DESKTOP.height + 1
    })
    .toBe(true)
  await expectInsideViewport(dialog, SMALL_DESKTOP)

  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Send feedback' }).first()).toBeFocused()
})

test('keeps a compact, scrollable panel on phones in both themes', async ({
  authenticatedWithThreadsPage,
}) => {
  const page = authenticatedWithThreadsPage
  await page.setViewportSize(PHONE)
  await page.emulateMedia({ reducedMotion: 'reduce' })

  for (const mode of ['dark', 'light'] as const) {
    await page.setViewportSize(PHONE)
    await pinAppearance(page, mode)
    const dialog = await openFeedback(page)
    await expect(dialog.getByTestId('feedback-panel-handle')).toBeHidden()
    await expectInsideViewport(dialog, PHONE)

    const box = await panelBox(dialog)
    expect(box.y).toBeGreaterThan(0)
    expect(box.height).toBeLessThan(PHONE.height - 24)

    const overflow = await page.evaluate(() => ({
      document: document.documentElement.scrollWidth,
      viewport: window.innerWidth,
    }))
    expect(overflow.document).toBeLessThanOrEqual(overflow.viewport)

    const title = dialog.getByLabel('Title')
    await title.scrollIntoViewIfNeeded()
    const titleColors = await title.evaluate((element) => ({
      color: getComputedStyle(element).color,
      background: getComputedStyle(element).backgroundColor,
    }))
    expect(contrastRatio(titleColors.color, titleColors.background)).toBeGreaterThanOrEqual(4.5)

    // A short viewport (or the software keyboard) turns the body into the
    // internal scroller while the actions stay reachable.
    await page.setViewportSize(SHORT_PHONE)
    await expect
      .poll(async () =>
        dialog.evaluate((element) => {
          const scroller = Array.from(element.querySelectorAll('div')).find(
            (candidate) => getComputedStyle(candidate).overflowY === 'auto',
          )
          return scroller ? scroller.scrollHeight > scroller.clientHeight : false
        }),
      )
      .toBe(true)
    const submit = dialog.getByRole('button', { name: 'Submit Report' })
    await submit.scrollIntoViewIfNeeded()
    await expect(submit).toBeVisible()
    const cancel = dialog.getByRole('button', { name: 'Cancel' })
    await cancel.scrollIntoViewIfNeeded()
    await expect(cancel).toBeVisible()
    await cancel.click()
    await expect(dialog).toHaveCount(0)
  }
})

test('growing the description at the top edge keeps the header and Close button accessible', async ({
  authenticatedWithThreadsPage,
}) => {
  const page = authenticatedWithThreadsPage
  await page.setViewportSize(REPORTED_DESKTOP)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await page.locator('main').waitFor({ state: 'visible' })

  const dialog = await openFeedback(page)
  const description = dialog.getByLabel('Description')
  await description.fill('Keep this text while resizing.')
  const handle = dialog.getByTestId('feedback-panel-handle')
  await handle.focus()
  // Shift+ArrowUp moves 40px at a time on this panel; drive it to the top margin.
  const steps = Math.ceil(REPORTED_DESKTOP.height / 40)
  for (let step = 0; step < steps; step++) await page.keyboard.press('Shift+ArrowUp')
  await expect.poll(async () => (await panelBox(dialog)).y).toBeCloseTo(8, 0)

  // Grow the actual resize-y textarea, without resizing the browser window.
  const field = await panelBox(description)
  const x = field.x + field.width - 5
  const y = field.y + field.height - 5
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x, y + 170, { steps: 10 })
  await page.mouse.up()
  await expect.poll(async () => (await panelBox(description)).height).toBeGreaterThan(field.height + 100)
  await expect.poll(async () => (await panelBox(dialog)).y).toBeGreaterThanOrEqual(7)
  await expectInsideViewport(dialog, REPORTED_DESKTOP)
  await expect(dialog.getByRole('button', { name: 'Close modal' })).toBeInViewport({ ratio: 1 })
  await expect(description).toHaveValue('Keep this text while resizing.')
})

test('shows the GitHub receipt and keeps a failed draft in the floating panel', async ({
  authenticatedWithThreadsPage,
  allowExpectedBrowserFailures,
}) => {
  const page = authenticatedWithThreadsPage
  allowExpectedBrowserFailures.allow(
    { category: 'console', message: 'bugReports' },
    { category: 'console', message: 'Failed to submit report' },
  )
  await page.setViewportSize(REPORTED_DESKTOP)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await page.locator('main').waitFor({ state: 'visible' })

  await page.route('**/api/v2/bugReports', (route) =>
    route.fulfill({
      json: {
        id: '6874',
        name: 'bugReports/6874',
        issue_url: 'https://github.com/JoshCLWren/comic-pile/issues/6874',
      },
    }),
  )
  let dialog = await openFeedback(page)
  await dialog.getByLabel('Title').fill('Receipt keeps its link')
  await dialog.getByLabel('Description').fill('A successful submit still confirms the issue.')
  await dialog.getByRole('button', { name: 'Submit Report' }).click()
  await expect(dialog.getByRole('status')).toContainText('Bug report sent')
  await expect(dialog.getByRole('link', { name: 'View issue #6874 on GitHub' })).toHaveAttribute(
    'href',
    'https://github.com/JoshCLWren/comic-pile/issues/6874',
  )
  await dialog.getByRole('button', { name: 'Done' }).click()
  await expect(dialog).toHaveCount(0)

  await page.unroute('**/api/v2/bugReports')
  await page.route('**/api/v2/bugReports', (route) =>
    route.fulfill({ status: 500, json: { detail: 'Simulated feedback failure' } }),
  )
  dialog = await openFeedback(page)
  await dialog.getByLabel('Title').fill('Failed submit keeps the draft')
  await dialog.getByLabel('Description').fill('Nothing is lost when GitHub rejects the report.')
  await dialog.getByRole('button', { name: 'Submit Report' }).click()
  await expect(dialog.getByText('Simulated feedback failure')).toBeVisible()
  await expect(dialog.getByLabel('Title')).toHaveValue('Failed submit keeps the draft')
  await expect(dialog.getByLabel('Description')).toHaveValue(
    'Nothing is lost when GitHub rejects the report.',
  )
})
