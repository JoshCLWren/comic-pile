/** #2298: large Reading Lists must remain reachable at tablet, phone and desktop sizes. */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread } from './helpers'
import { createReadingList, getFirstIssueId } from './cbl-replace-review.fixtures'

for (const viewport of [{width:800,height:1094},{width:820,height:1180},{width:390,height:844},{width:1440,height:900}]) {
  test(`canonical Reading List entries remain reachable at ${viewport.width}×${viewport.height}`, async ({ authenticatedPage: page }) => {
    await page.setViewportSize(viewport)
    const issueIds: number[] = []
    for (let i = 1; i <= 14; i += 1) {
      const thread = await createThread(page, { title: `Responsive Series ${i}`, issues_remaining: 1, total_issues: 1 })
      issueIds.push(await getFirstIssueId(page, thread.id))
    }
    const id = await createReadingList(page, 'Responsive Reading List', 'Page scroll regression', issueIds)
    await page.goto(`/reading-lists/${id}`)
    const list = page.getByRole('list', { name: 'Custom list ordered issues' })
    await expect(list).toContainText('Responsive Series 14')
    expect(await list.evaluate(element => {
      const style = getComputedStyle(element)
      return style.overflowY !== 'auto' && style.overflowY !== 'scroll' && element.scrollHeight <= element.clientHeight + 1
    })).toBe(true)
    await list.getByText('Responsive Series 14', { exact: false }).first().scrollIntoViewIfNeeded()
    await expect(list.getByText('Responsive Series 14', { exact: false }).first()).toBeInViewport()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
  })
}
