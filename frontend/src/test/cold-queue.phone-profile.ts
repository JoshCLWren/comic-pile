import { writeFile } from 'node:fs/promises'
import { expect, test } from './fixtures'
import { apiHeaders, createThreadWithIssues, signIn } from './directReadRunSupport'
import { isAuthResponse, SELECTORS } from './helpers'

// API fixture setup never navigates the fresh mobile browser context.
test('measures first navigation until the seeded Queue card is visible', async ({ page, request, testUser }, testInfo) => {
  const title = 'Cold phone queue fixture'
  const registered = await request.post('/api/v2/auth/register', { data: testUser })
  expect(registered.ok()).toBeTruthy()
  const login = await request.post('/api/v2/auth/login', {
    data: { username: testUser.username, password: testUser.password },
  })
  expect(login.ok()).toBeTruthy()
  const auth: unknown = await login.json()
  if (!isAuthResponse(auth)) throw new Error('Fixture login returned no access token')
  await createThreadWithIssues(request, await apiHeaders(request, auth.access_token), title, 1)
  await signIn(page, auth.access_token)

  const response = await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  expect(response?.ok()).toBe(true)
  await expect(page.locator(SELECTORS.threadList.threadItem).filter({ hasText: title })).toBeVisible()
  const timing = await page.evaluate(() => {
    const observedCardMs = Math.round(performance.now())
    const nav = performance.getEntriesByType('navigation')[0]
    if (!(nav instanceof PerformanceNavigationTiming)) throw new Error('No navigation timing')
    return {
      documentFirstByteMs: Math.round(nav.responseStart),
      domContentLoadedMs: Math.round(nav.domContentLoadedEventEnd),
      observedCardMs,
    }
  })
  await writeFile(testInfo.outputPath('sample.json'), JSON.stringify({
    profile: testInfo.project.name,
    commit: process.env.GITHUB_SHA,
    viewport: page.viewportSize(),
    timing,
  }, null, 2) + '\n')
})
