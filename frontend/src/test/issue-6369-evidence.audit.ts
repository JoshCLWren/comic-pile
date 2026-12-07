import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'

// Temporary local evidence capture for issue #6369. Never committed.
const OUTPUT = join(process.cwd(), 'test-results', 'issue-6369-evidence')

test.describe.configure({ mode: 'serial' })

for (const viewport of [
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'phone', width: 390, height: 844 },
]) {
  test(`capture queue and thread detail ${viewport.name}`, async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await mkdir(OUTPUT, { recursive: true })
    await page.setViewportSize({ width: viewport.width, height: viewport.height })

    const threadId = await page.evaluate(async () => {
      const token = localStorage.getItem('auth_token')
      const response = await fetch('/api/v2/threads?page_size=1', {
        headers: { Authorization: `Bearer ${token}` },
      })
      const payload = (await response.json()) as { threads?: Array<{ id: number }> }
      return payload.threads?.[0]?.id ?? null
    })
    expect(threadId).not.toBeNull()

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await page.locator('[data-app-shell-ready]').waitFor({ state: 'visible' })
    await page.locator('main').waitFor({ state: 'visible' })
    await page.evaluate(async () => {
      await document.fonts.ready
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    })
    await page.screenshot({
      path: join(OUTPUT, `queue-${viewport.name}.png`),
      fullPage: true,
      animations: 'disabled',
    })

    await page.goto(`/thread/${threadId}`, { waitUntil: 'domcontentloaded' })
    await page.locator('[data-testid="series-detail-hero"]').waitFor({ state: 'visible' })
    await page.evaluate(async () => {
      await document.fonts.ready
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    })
    await page.screenshot({
      path: join(OUTPUT, `thread-detail-${viewport.name}.png`),
      fullPage: true,
      animations: 'disabled',
    })
  })
}
