/**
 * #6641: the exact owned issue's cover-forward detail keeps origin focus on
 * close and composes wide/tall layouts from the same existing entrypoints.
 *
 * These cases replace the retired non-asserting debug probes: Queue's inline
 * toggle and Roll's candidate action sheet must both return focus to the
 * control the reader came from, and the panel must switch from a two-column
 * cover-left composition to a title-first stack without horizontal overflow.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import {
  createThread,
  gotoRollPage,
  rollPoolThreadByTitle,
  waitForQueueReady,
  SELECTORS,
} from './helpers'
import { openRollCandidates } from './rollCandidates'

/** Small opaque SVG so the cover never hits an external image optimizer. */
const COVER_DATA_URI = (() => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="#334155"/></svg>'
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
})()

const INTELLIGENCE = {
  comicvine_issue_id: '555',
  comicvine_url: null,
  series_name: 'Saga',
  series_id: 12,
  publisher: 'Image Comics',
  issue_number: '3',
  name: 'Chapter Three',
  description: 'A marriage under fire.',
  image_url: COVER_DATA_URI,
  cover_date: '2024-01-01',
  store_date: null,
  creators: [{ creator_id: null, name: 'Fiona Staples', roles: ['artist', 'cover'] }],
  story_arcs: [],
  metadata_status: 'complete',
}

async function installProviderRoutes(page: Page): Promise<void> {
  await page.route('**/v1/issues/*/comicvine*', (route) => route.fulfill({ json: INTELLIGENCE }))
  await page.route('**/v2/issues/*/comicvine*', (route) => route.fulfill({ json: INTELLIGENCE }))
}

async function openQueueManualRead(page: Page, title: string) {
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
  const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title })
  await row.getByRole('button', { name: 'Read & Rate', exact: true }).click()
  const panel = page.getByTestId('direct-read-issue-panel')
  await expect(panel).toBeVisible()
  return panel
}

async function readBoxes(page: Page, testIds: readonly string[]) {
  const boxes: Record<string, { x: number; y: number; width: number; height: number } | null> = {}
  for (const testId of testIds) {
    boxes[testId] = await page.getByTestId(testId).boundingBox()
  }
  return boxes
}

test.describe('#6641 direct-read origin focus', () => {
  test('Queue close returns focus to the Read & Rate control that opened the panel', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, { title: 'Queue Focus Origin', issues_remaining: 2, total_issues: 2 })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)

    const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: 'Queue Focus Origin' })
    const open = row.getByRole('button', { name: 'Read & Rate', exact: true })
    await open.focus()
    await page.keyboard.press('Enter')

    const panel = page.getByTestId('direct-read-issue-panel')
    await expect(panel).toBeVisible()

    const hide = row.getByRole('button', { name: 'Hide issue actions', exact: true })
    await hide.focus()
    await page.keyboard.press('Enter')
    await expect(panel).toHaveCount(0)

    // The close toggle is a different element from the opener; focus must go
    // back to the control the reader used to reach the panel, not document.body.
    await expect(open).toBeFocused()
  })

  test('Roll cancel returns focus to the candidates trigger that opened the reader', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    page.on('console', (message) => console.log('BROWSER', message.text()))
    await createThread(page, { title: 'Roll Focus Origin', issues_remaining: 2, total_issues: 2 })
    await gotoRollPage(page)
    await openRollCandidates(page)
    // Selecting a face closes the picker; the trigger is the stable control the
    // reader returns to once the action sheet and reading stage are gone.
    const trigger = page.getByTestId('roll-candidates-trigger')
    await rollPoolThreadByTitle(page, 'Roll Focus Origin').click()

    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: 'Read in the reader' }).first().click()

    const panel = page.getByTestId('direct-read-issue-panel')
    await expect(panel).toBeVisible()
    const cancel = panel.getByRole('button', { name: 'Cancel reading' })
    await expect(cancel).toBeVisible()
    await cancel.click()
    await expect(panel).toHaveCount(0)

    console.log('ROLL ACTIVE', await page.evaluate(() => ({
      tag: document.activeElement?.tagName,
      testId: document.activeElement?.getAttribute('data-testid'),
      text: document.activeElement?.textContent?.slice(0, 40),
    })))
    await expect(trigger).toBeFocused()
  })
})

test.describe('#6641 cover-forward composition', () => {
  test('desktop places the cover left and orders actions, credits, history then mapping', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 1280, height: 900 })
    await createThread(page, { title: 'Layout Origin', issues_remaining: 2, total_issues: 2 })
    await installProviderRoutes(page)
    const panel = await openQueueManualRead(page, 'Layout Origin')

    await expect(panel.getByTestId('direct-read-issue-title')).toBeVisible()
    await expect(panel.getByTestId('direct-read-series-publisher')).toContainText(
      'Saga · Image Comics · #3',
    )
    await expect(panel.getByTestId('comic-summary')).toContainText('A marriage under fire.')
    await expect(panel.getByText('Fiona Staples')).toBeVisible()

    const boxes = await readBoxes(page, [
      'direct-read-issue-cover',
      'direct-read-issue-title',
      'direct-read-issue-actions',
      'comic-summary',
      'direct-read-issue-history',
      'direct-read-issue-mapping',
    ])
    console.log('DESKTOP BOXES', JSON.stringify(boxes))
    console.log('DESKTOP WIDTHS', await page.evaluate(() => {
      const details = document.querySelector('[data-testid="direct-read-comic-details"]')
      const panel = document.querySelector('[data-testid="direct-read-issue-panel"]')
      return { details: details?.clientWidth, panel: panel?.clientWidth, viewport: window.innerWidth }
    }))
    for (const [testId, box] of Object.entries(boxes)) expect(box, testId).not.toBeNull()
    const cover = boxes['direct-read-issue-cover']!
    const title = boxes['direct-read-issue-title']!
    const actions = boxes['direct-read-issue-actions']!
    const credits = boxes['comic-summary']!
    const history = boxes['direct-read-issue-history']!
    const mapping = boxes['direct-read-issue-mapping']!

    // Cover is a left column; the title column starts to its right.
    expect(cover.x + cover.width).toBeLessThanOrEqual(title.x + 1)
    // Right column reads top-to-bottom: title, actions, credits, history, mapping.
    expect(title.y).toBeLessThan(actions.y)
    expect(actions.y).toBeLessThan(credits.y)
    expect(credits.y).toBeLessThan(history.y)
    expect(history.y).toBeLessThan(mapping.y)
  })

  test('mobile stacks title, stable cover, then actions without horizontal overflow', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    await createThread(page, { title: 'Stacked Origin', issues_remaining: 2, total_issues: 2 })
    await installProviderRoutes(page)
    const panel = await openQueueManualRead(page, 'Stacked Origin')
    await expect(panel.getByTestId('direct-read-issue-title')).toBeVisible()

    const boxes = await readBoxes(page, [
      'direct-read-issue-title',
      'direct-read-issue-cover',
      'direct-read-issue-actions',
    ])
    for (const [testId, box] of Object.entries(boxes)) expect(box, testId).not.toBeNull()
    const title = boxes['direct-read-issue-title']!
    const cover = boxes['direct-read-issue-cover']!
    const actions = boxes['direct-read-issue-actions']!

    // Mobile order is title first, then the full-width stable cover, then the
    // exact actions. The cover keeps its 2:3 art ratio rather than collapsing.
    expect(title.y).toBeLessThan(cover.y)
    expect(cover.y).toBeLessThan(actions.y)
    expect(cover.width / cover.height).toBeGreaterThan(0.6)
    expect(cover.width / cover.height).toBeLessThan(0.72)

    const geometry = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      viewportWidth: window.innerWidth,
      panelWidth: document.querySelector('[data-testid="direct-read-issue-panel"]')?.scrollWidth ?? 0,
      panelClientWidth: document.querySelector('[data-testid="direct-read-issue-panel"]')?.clientWidth ?? 0,
    }))
    expect(geometry.scrollWidth).toBeLessThanOrEqual(geometry.viewportWidth)
    expect(geometry.panelWidth).toBeLessThanOrEqual(geometry.panelClientWidth + 1)
  })
})
