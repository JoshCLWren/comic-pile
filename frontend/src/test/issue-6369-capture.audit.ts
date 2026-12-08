import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'

const OUTPUT = process.env.CAPTURE_OUT || '/tmp/opencode/captures'

const VIEWPORTS = [
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'phone', width: 390, height: 844 },
]

async function settle(page: import('@playwright/test').Page): Promise<void> {
  await expect(page.getByText('Loading page...', { exact: true })).toBeHidden()
  await page.locator('[data-app-shell-ready]').waitFor({ state: 'visible' })
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

test.describe('issue 6369 evidence capture', () => {
  test.describe.configure({ mode: 'serial' })

  test.beforeAll(async () => {
    await mkdir(join(OUTPUT, 'queue'), { recursive: true })
    await mkdir(join(OUTPUT, 'thread-detail'), { recursive: true })
  })

  for (const viewport of VIEWPORTS) {
    test(`queue ${viewport.name}`, async ({ authenticatedWithThreadsPage }) => {
      const page = authenticatedWithThreadsPage
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/queue', { waitUntil: 'domcontentloaded' })
      await settle(page)
      await page.screenshot({
        path: join(OUTPUT, 'queue', `queue-${viewport.name}.png`),
        fullPage: true,
        animations: 'disabled',
        caret: 'hide',
      })
    })

    test(`thread detail ${viewport.name}`, async ({ authenticatedWithThreadsPage }) => {
      const page = authenticatedWithThreadsPage
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/queue', { waitUntil: 'domcontentloaded' })
      await settle(page)
      await page.getByRole('button', { name: /^Open / }).first().click()
      await page.waitForURL(/\/thread\/\d+/)
      await expect(page.locator('[aria-label="Next issue availability"]')).toBeVisible()
      await expect(page.getByText('Dependencies', { exact: true })).toBeVisible()
      await settle(page)
      await page.screenshot({
        path: join(OUTPUT, 'thread-detail', `thread-detail-${viewport.name}.png`),
        fullPage: true,
        animations: 'disabled',
        caret: 'hide',
      })
    })
  }
})
