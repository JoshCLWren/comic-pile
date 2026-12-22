import { expect, test } from './fixtures'
import {
  readAppScrollState,
  scrollAppUntil,
  waitForQueueReady,
} from './helpers'

/** Issue #7830: Queue navigation keeps the reader's place and browse state. */
test.describe('Queue return position (#7830)', () => {
  test.describe.configure({ timeout: 480_000 })

  for (const returnMode of ['browser back', 'Queue breadcrumb'] as const) {
    test(`returns to the same comic by ${returnMode}`, async ({ authenticatedWithLargeQueuePage }) => {
      const page = authenticatedWithLargeQueuePage
      await page.setViewportSize({ width: 1440, height: 900 })
      await page.goto('/queue', { waitUntil: 'domcontentloaded' })
      await waitForQueueReady(page)

      const search = page.getByRole('textbox', { name: 'Search series' })
      await search.fill('Test Thread')
      await search.press('Enter')
      await page.getByRole('button', { name: 'Title', exact: true }).click()
      await expect(page.getByTestId('queue-thread-item').first()).toBeVisible()

      await scrollAppUntil(
        page,
        async () => page.getByTestId('queue-thread-item').filter({ hasText: 'Test Thread 40' }).isVisible(),
        'Test Thread 40',
      )
      const opened = page.getByTestId('queue-thread-item').filter({ hasText: 'Test Thread 40' })
      const scrollBefore = await readAppScrollState(page)
      await opened.getByRole('button', { name: 'Open Test Thread 40' }).last().click()
      await expect(page).toHaveURL(/\/thread\//)

      if (returnMode === 'browser back') {
        await page.goBack()
      } else {
        await page.getByRole('link', { name: 'Queue', exact: true }).click()
      }
      await waitForQueueReady(page)

      await expect(search).toHaveValue('Test Thread')
      await expect(page.getByRole('button', { name: 'Title', exact: true })).toHaveAttribute('aria-pressed', 'true')
      await expect(page.getByTestId('queue-thread-item').filter({ hasText: 'Test Thread 40' })).toBeVisible()
      await expect(page.getByTestId('queue-thread-item').filter({ hasText: 'Test Thread 40' }).getByRole('button', { name: 'Open Test Thread 40' }).last()).toBeFocused()
      await expect.poll(async () => (await readAppScrollState(page)).rootScrollTop).toBeGreaterThan(scrollBefore.rootScrollTop - 100)
    })
  }
})
