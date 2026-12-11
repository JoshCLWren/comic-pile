/**
 * #6291 / A3: two synthetic readers discover and adopt the same shared CBL
 * definition through Chromium against the real API. Each reader gets their own
 * participation, read progress stays personal, and removing one adoption
 * leaves the shared definition and the other reader unchanged.
 *
 * Shared-definition catalog rows are produced by the V12/V13 backfill, so the
 * seed helper writes those canonical rows while every reader action below
 * travels through the real HTTP API and real per-reader database state.
 */
import type {
  APIRequest,
  APIRequestContext,
  APIResponse,
  Browser,
  Page,
} from '@playwright/test'
import { expect, test } from './fixtures'
import {
  seedSharedDefinition,
  type SeededSharedDefinition,
} from './shared-cbl-definition-seed'

type SeededReader = {
  id: number
  token: string
  csrf: string
  request: APIRequestContext
}

let readerCounter = 0

async function expectOk(response: APIResponse): Promise<unknown> {
  const body = await response.text()
  expect(response.ok(), `${response.url()} -> ${response.status()} ${body}`).toBeTruthy()
  // SAFETY: response body is guaranteed valid JSON from API boundary; parsed
  // type will be narrowed by callers per their expected domain type.
  return body ? JSON.parse(body) : null
}

function bearer(reader: Pick<SeededReader, 'token'>): Record<string, string> {
  // SAFETY: The Authorization header with Bearer token is the only header
  // required for API authentication; the reader.token is guaranteed valid by
  // the registration logic above.
  return { Authorization: `Bearer ${reader.token}` }
}

function mutationHeaders(reader: SeededReader): Record<string, string> {
  // SAFETY: This mutation header always contains exactly two keys:
  // Authorization (Bearer token) and X-CSRF-Token, both validated during
  // reader registration; no additional or missing headers are possible.
  return {
    ...bearer(reader),
    'X-CSRF-Token': reader.csrf,
  }
}

/**
 * Register one reader on its own request context so each reader keeps its own
 * login and double-submit CSRF cookie. Two readers must never share a cookie
 * jar, otherwise reader A's mutation would present reader B's CSRF token.
 */
async function registerReader(
  playwright: APIRequest,
  label: string,
): Promise<SeededReader> {
  const suffix = `${Date.now()}_${++readerCounter}_${process.pid}`
  const username = `shared_${label}_${suffix}`
  const password = 'TestPass123!'
  const request = await playwright.newContext({
    baseURL: process.env.BASE_URL ?? 'http://127.0.0.1:9000',
  })
  // Auth rate limits are per client IP. Give each synthetic reader its own
  // documentation-range address so parallel regression specs cannot exhaust a
  // shared 127.0.0.1 bucket, and retries stay independent.
  const clientIp = `198.51.100.${(readerCounter % 250) + 1}`

  await expectOk(
    await request.post('/api/v2/auth/register', {
      headers: { 'X-Forwarded-For': clientIp },
      data: { username, email: `${username}@example.com`, password },
    }),
  )
  // SAFETY: expectOk guarantees valid JSON from the API boundary; the logging
  // in of a synthetic reader always succeeds with an access_token per the
  // auth contract, and the response is parsed at the HTTP boundary.
  const tokens = (await expectOk(
    await request.post('/api/v2/auth/login', {
      headers: { 'X-Forwarded-For': clientIp },
      data: { username, password },
    }),
  )) as { access_token: string }
  const me = (await expectOk(
    await request.get('/api/v2/auth/me', {
      headers: bearer({ token: tokens.access_token }),
    }),
  // SAFETY: expectOk guarantees valid JSON from the API boundary; the me
  // endpoint always returns a user id per the session contract.
  )) as { id: number }
  const csrf = (await expectOk(
    await request.get('/api/v2/auth/csrf', {
      headers: bearer({ token: tokens.access_token }),
    }),
  // SAFETY: expectOk guarantees valid JSON from the API boundary; the csrf
  // endpoint always returns a csrf_token per the double-submit cookie contract.
  )) as { csrf_token: string }

  return { id: me.id, token: tokens.access_token, csrf: csrf.csrf_token, request }
}

async function openCblBrowser(
  browser: Browser,
  token: string,
): Promise<{ page: Page; close: () => Promise<void> }> {
  const baseURL = process.env.BASE_URL ?? 'http://127.0.0.1:9000'
  const context = await browser.newContext({ baseURL })
  const page = await context.newPage()
  await page.addInitScript((accessToken: string) => {
    localStorage.setItem('auth_token', accessToken)
    const scopedWindow = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
    scopedWindow.__COMIC_PILE_ACCESS_TOKEN = accessToken
  }, token)
  await page.goto('/cbl-sources', { waitUntil: 'domcontentloaded' })
  return { page, close: () => context.close() }
}

function definitionCard(page: Page, definitionId: number) {
  return page.getByTestId(`global-cbl-definition-${definitionId}`)
}

async function openOwnedList(
  page: Page,
  card: ReturnType<typeof definitionCard>,
): Promise<number> {
  const openList = card.getByRole('link', { name: 'Open my list' })
  await expect(openList).toBeVisible()
  await openList.click()
  await expect(page).toHaveURL(/\/reading-lists\/\d+$/)
  await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
  const listId = Number(new URL(page.url()).pathname.split('/').pop())
  expect(Number.isSafeInteger(listId)).toBeTruthy()

  // Open the reader view of the same owned list. This is the surface that
  // reads the shared definition's authored order plus this reader's progress.
  await page.getByRole('button', { name: 'Read this list' }).click()
  await expect(page.getByTestId('shared-definition-reader-panel')).toBeVisible()
  return listId
}

async function markIssueRead(reader: SeededReader, issueId: number): Promise<void> {
  await expectOk(
    await reader.request.post(`/api/v2/issues/${issueId}/read-markers`, {
      headers: mutationHeaders(reader),
    }),
  )
}

async function definitionDetail(
  reader: SeededReader,
  definitionId: number,
): Promise<{ my_adoption_id: number | null }> {
  return (await expectOk(
    await reader.request.get(`/api/v2/globalCblDefinitions/${definitionId}`, {
      headers: bearer(reader),
    }),
  // SAFETY: expectOk guarantees valid JSON from the API boundary; the
  // globalCblDefinitions lookup always returns my_adoption_id null or a
  // numeric adoption id per the per-reader state contract.
  )) as { my_adoption_id: number | null }
}

test.describe('shared CBL definition two-reader acceptance', () => {
  test('both readers adopt one definition, keep personal progress, and one removal leaves the other unchanged', async ({
    browser,
    playwright,
  }) => {
    const readerA = await registerReader(playwright.request, 'authority')
    const readerB = await registerReader(playwright.request, 'other')
    const seed: SeededSharedDefinition = seedSharedDefinition({
      label: `${Date.now()}_${process.pid}`,
      authorityUserId: readerA.id,
      otherReaderUserId: readerB.id,
    })

    let pageA: Awaited<ReturnType<typeof openCblBrowser>> | null = null
    let pageB: Awaited<ReturnType<typeof openCblBrowser>> | null = null

    try {
      pageA = await openCblBrowser(browser, readerA.token)
      pageB = await openCblBrowser(browser, readerB.token)

      // Both readers discover the same definition and start unenrolled.
      for (const page of [pageA.page, pageB.page]) {
        const card = definitionCard(page, seed.definitionId)
        await expect(card).toBeVisible()
        await expect(card).toContainText(seed.definitionName)
        await expect(card.getByRole('button', { name: 'Adopt' })).toBeVisible()
      }

      // Reader A enrolls through Chromium, then records progress on their own
      // mapped issue before opening the generated Reading List reader.
      const cardA = definitionCard(pageA.page, seed.definitionId)
      await cardA.getByRole('button', { name: 'Adopt' }).click()
      await expect(cardA.getByTestId(`global-cbl-adopted-${seed.definitionId}`)).toBeVisible()
      await markIssueRead(readerA, seed.readerA.issueIds[0])
      const listA = await openOwnedList(pageA.page, cardA)
      const panelA = pageA.page.getByTestId('shared-definition-reader-panel')
      await expect(panelA).toContainText(seed.definitionName)
      await expect(pageA.page.getByTestId('reading-list-reader-entry').first()).toContainText(
        'Completed',
      )

      // Reader B is still unenrolled after A's adoption.
      await pageB.page.reload({ waitUntil: 'domcontentloaded' })
      const cardB = definitionCard(pageB.page, seed.definitionId)
      await expect(cardB.getByRole('button', { name: 'Adopt' })).toBeVisible()
      await expect(cardB.getByTestId(`global-cbl-adopted-${seed.definitionId}`)).toHaveCount(0)

      // B enrolls independently. B's issues map to the same shared identities,
      // but B's progress is separate: nothing was marked read for B.
      await cardB.getByRole('button', { name: 'Adopt' }).click()
      await expect(cardB.getByTestId(`global-cbl-adopted-${seed.definitionId}`)).toBeVisible()
      const listB = await openOwnedList(pageB.page, cardB)
      const panelB = pageB.page.getByTestId('shared-definition-reader-panel')
      await expect(panelB).toContainText(seed.definitionName)
      const rowsB = pageB.page.getByTestId('reading-list-reader-entry')
      await expect(rowsB).toHaveCount(2)
      await expect(rowsB.first()).not.toContainText('Completed')

      // A removes only their own adoption. The definition remains, A's old
      // participation is gone, and B's participation/progress is untouched.
      await pageA.page.goto('/cbl-sources', { waitUntil: 'domcontentloaded' })
      const removalCard = definitionCard(pageA.page, seed.definitionId)
      await expect(removalCard).toBeVisible()
      await removalCard.getByRole('button', { name: 'Remove adoption' }).click()
      await expect(removalCard.getByRole('button', { name: 'Adopt' })).toBeVisible()
      await expect(pageA.page.getByRole('status').filter({ hasText: 'Adoption removed' })).toBeVisible()

      const detailA = await definitionDetail(readerA, seed.definitionId)
      const detailB = await definitionDetail(readerB, seed.definitionId)
      expect(detailA.my_adoption_id).toBeNull()
      expect(detailB.my_adoption_id).not.toBeNull()

      const removedList = await readerA.request.get(`/api/v2/reading-lists/${listA}`, {
        headers: bearer(readerA),
      })
      expect(removedList.status()).toBe(404)

      // B's browser still shows the adopted definition and the same personal
      // Reading List after A's removal.
      await pageB.page.goto('/cbl-sources', { waitUntil: 'domcontentloaded' })
      const survivingCard = definitionCard(pageB.page, seed.definitionId)
      await expect(survivingCard).toBeVisible()
      await expect(survivingCard.getByTestId(`global-cbl-adopted-${seed.definitionId}`)).toBeVisible()
      await openOwnedList(pageB.page, survivingCard)
      await expect(pageB.page.getByTestId('shared-definition-reader-panel')).toContainText(
        seed.definitionName,
      )
      const survivingRows = pageB.page.getByTestId('reading-list-reader-entry')
      await expect(survivingRows).toHaveCount(2)
      await expect(survivingRows.first()).not.toContainText('Completed')

      const survivingList = await readerB.request.get(`/api/v2/reading-lists/${listB}`, {
        headers: bearer(readerB),
      })
      expect(survivingList.ok()).toBeTruthy()
    } finally {
      await pageA?.close()
      await pageB?.close()
      await readerA.request.dispose()
      await readerB.request.dispose()
      seed.cleanup()
    }
  })
})
