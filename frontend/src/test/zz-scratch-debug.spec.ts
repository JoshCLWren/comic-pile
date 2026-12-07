import { expect, test } from '@playwright/test'

test('glob probe', async ({ page }) => {
  const hits: string[] = []
  await page.route('**/api/v2/comicvine/issues/*/identity:confirm**', (route) => {
    hits.push('confirm:' + new URL(route.request().url()).pathname)
    return route.fulfill({ json: { ok: true } })
  })
  await page.route('**/api/v2/comicvine/issues/*/identity', (route) => {
    hits.push('identity:' + new URL(route.request().url()).pathname)
    return route.fulfill({ json: { ok: true } })
  })
  await page.route('**/api/**', (route) => {
    hits.push(`fallback:${route.request().method()}:${new URL(route.request().url()).pathname}`)
    return route.continue()
  })
  await page.goto('/')
  const status = await page.evaluate(async () => {
    const post = await fetch('/api/v2/comicvine/issues/5/identity:confirm', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ comicvine_issue_id: 1 }),
    })
    const get = await fetch('/api/v2/comicvine/issues/5/identity')
    return { post: post.status, get: get.status }
  })
  console.log('hits', JSON.stringify(hits))
  console.log('status', JSON.stringify(status))
  expect(hits.some((hit) => hit.startsWith('confirm'))).toBe(true)
})