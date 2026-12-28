import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const titles = ['Ultimate Black Panther', 'Black Panther by Christopher Priest: The Client and Other Stories']
const rows = titles.map((title, index) => ({
  id: 101 + index, title, status: 'active', queue_position: [21, 28][index],
  next_unread_issue_number: ['13', '3'][index], issues_remaining: [12, 4][index],
  total_issues: 24, series_cover_image_url: FIXTURE_COVER_URL, series_metadata: null,
  tags: [], notes: null,
}))

for (const [width, height] of [[1793, 832], [1440, 900], [390, 844]]) {
  test(`#6740 both matches and their real actions fit at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height })
    await installFixtures(page, { value: 6 })
    await page.route('**/v2/threads?*', async route => {
      const otherCollection = new URL(route.request().url()).searchParams.has('collection')
      await route.fulfill({ json: { threads: otherCollection ? [] : rows, active_count: 264,
        filtered_count: otherCollection ? 0 : 2, next_page_token: null } })
    })
    await page.route('**/v2/reading-order-groups:resolveMemberships', route => route.fulfill({ json: { memberships: [] } }))
    await page.route('**/v2/reading-boundaries', route => route.fulfill({ json: { evaluator: 'enabled', threads: {
      102: { thread_id: 102, state: 'blocked', summary: 'Read the earlier issue first.', blockers: [] },
    } } }))
    await page.goto('/queue')
    const cards = page.getByTestId('queue-thread-item')
    await expect(cards).toHaveCount(2)
    const listWidth = await page.getByTestId('queue-thread-list').evaluate(node => node.getBoundingClientRect().width)
    const readGeometry = () => cards.evaluateAll(nodes => nodes.map(node => {
      const rect = node.getBoundingClientRect()
      const heading = node.querySelector('h3')
      return {
        width: rect.width,
        titleWidth: heading?.getBoundingClientRect().width ?? 0,
        titleHeight: heading?.getBoundingClientRect().height ?? 0,
      }
    }))
    const baseGeometry = await readGeometry()
    const search = page.getByRole('textbox', { name: 'Search series' })
    await search.fill('black pa')
    await search.press('Enter')
    await expect(cards).toHaveCount(2)
    // Search results keep the base My Comics single-column list (#8214).
    await expect(page.getByTestId('queue-gallery-row')).toHaveCount(0)
    const searchGeometry = await readGeometry()
    for (const [index, card] of searchGeometry.entries()) {
      expect(card.width, 'search results stay full-width list rows').toBeGreaterThan(listWidth * 0.8)
      expect(Math.abs(card.width - baseGeometry[index].width), 'search rows match the base row width').toBeLessThanOrEqual(1)
      expect(Math.abs(card.titleWidth - baseGeometry[index].titleWidth), 'search titles match the base title width').toBeLessThanOrEqual(1)
      expect(Math.abs(card.titleHeight - baseGeometry[index].titleHeight), 'search titles match the base title height').toBeLessThanOrEqual(1)
    }
    const scroll = () => page.locator('#root').evaluate(root => root.scrollTop)
    const anchor = await scroll()
    for (const [index, row] of rows.entries()) {
      const card = cards.nth(index)
      // Search rows are short wide rows too (#7827); each starts collapsed.
      const toggle = card.getByRole('button', { name: `Show details for ${row.title}` })
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      const title = card.getByRole('heading', { name: row.title })
      await expect(title).toBeInViewport({ ratio: 1 })
      await expect(card.getByText(`Next #${row.next_unread_issue_number}`)).toBeInViewport({ ratio: 1 })
      const cover = await card.getByTestId('queue-thread-series-cover').boundingBox()
      expect(cover).not.toBeNull()
      expect(cover!.width / cover!.height).toBeCloseTo(2 / 3, 1)
      const actions = card.getByRole('button', { name: 'Series actions' })
      await expect(actions).toBeInViewport({ ratio: 1 })
      if (index === 1) await expect(card.getByText('Blocked', { exact: true })).toBeInViewport()
      await actions.press('Enter')
      const remove = page.getByRole('menuitem', { name: 'Remove from My Comics' })
      await expect(remove).toBeInViewport({ ratio: 1 })
      await remove.click()
      const dialog = page.getByTestId('remove-thread-dialog')
      await expect(dialog).toContainText(row.title)
      await dialog.getByRole('button', { name: 'Cancel' }).click()
      await expect(actions).toBeFocused()
      expect(await scroll()).toBe(anchor)
      await expect(search).toHaveValue('black pa')

      // Details stay out of the compact row until the reader expands it.
      await toggle.click()
      await expect(card.getByText(`${row.issues_remaining} issues remaining`)).toBeVisible()
      await expect(card.getByTestId('series-unmapped')).toBeVisible()
      await card.getByRole('button', { name: `Hide details for ${row.title}` }).click()
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    }
  })
}
