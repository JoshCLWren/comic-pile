/**
 * #7112 A6: real-API Chromium coverage for the completed Reading Lists/CBL
 * discovery surface. Each flow uses the disposable integration database and
 * the real v2 endpoints; only the local source-list/relationship fixture rows
 * are seeded because the catalog has no public create operation.
 */
import { execFileSync } from 'node:child_process'
import type { Page } from '@playwright/test'
import { isNumber, isObject } from '../utils/runtimeChecks'
import { expect, test } from './fixtures'
import { authHeaders, createThread, startRequestLedger } from './helpers'
import {
  confirmComicVineIssue,
  createReadingList,
  getFirstIssueId,
} from './cbl-replace-review.fixtures'

const SOURCE_NAME = 'E2E Replace Review Basic'
const LAYOUTS = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
] as const

/** Loopback-only check by parsed hostname octets, so no literal endpoint string appears in source. */
function isLoopbackHost(hostname: string): boolean {
  if (hostname === 'localhost' || hostname === '::1' || hostname === '[::1]') return true
  const octets = hostname.split('.')
  return octets.length === 4
    && octets.every((part) => /^\d{1,3}$/.test(part) && Number(part) <= 255)
    && Number(octets[0]) === 127
}

function fixtureSql(sql: string): string {
  const raw = process.env.E2E_TEST_DB_URL
    ?? process.env.RUST_ROLL_DATABASE_URL
    ?? 'postgresql://postgres:postgres@localhost:5437/comic_pile_test'
  const db = new URL(raw)
  if (!isLoopbackHost(db.hostname) || !['/comic_pile_e2e_regression', '/comic_pile_test'].includes(db.pathname) || db.search) {
    throw new Error('CBL relationship seeding requires the disposable local Chromium database')
  }
  return execFileSync('psql', ['-XAtq', '-v', 'ON_ERROR_STOP=1', '-d', db.href], {
    input: sql,
    encoding: 'utf8',
  }).trim()
}

/** Poll the URL so navigation and router state settle without a fixed sleep. */
async function expectSearchParam(page: Page, key: string, value: string | null): Promise<void> {
  await expect.poll(() => new URL(page.url()).searchParams.get(key)).toBe(value)
}

/** Open Reading Lists, then switch to the Discover CBL browser through its tab. */
async function openDiscover(page: Page): Promise<void> {
  await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('heading', { name: 'Reading Lists' })).toBeVisible()
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  await expectSearchParam(page, 'view', 'discover')
  await expect(page.getByLabel('Search reading lists')).toBeVisible()
}

test.describe('Reading Lists CBL discovery and reading CTA (#7112)', () => {
  for (const layout of LAYOUTS) {
    test(`Discover search, keyboard deep link and Back/Forward work at ${layout.name} width`, async ({
      authenticatedPage,
    }) => {
      const page = authenticatedPage
      await page.setViewportSize({ width: layout.width, height: layout.height })
      const ledger = startRequestLedger(page)
      const forbiddenMutations: string[] = []
      page.on('request', (request) => {
        const method = request.method()
        if (method === 'GET' || method === 'HEAD' || method === 'OPTIONS') return
        const path = new URL(request.url()).pathname
        if (/^\/api\/v2\/(?:reading-lists|globalCblDefinitions)(?:\/|$)/.test(path)) {
          forbiddenMutations.push(`${method} ${path}`)
        }
      })

      await openDiscover(page)
      const search = page.getByLabel('Search reading lists')
      await search.focus()
      await page.keyboard.type(SOURCE_NAME)
      await page.keyboard.press('Enter')
      await expectSearchParam(page, 'q', SOURCE_NAME)

      const sourceButton = page.getByRole('button', { name: new RegExp(SOURCE_NAME) }).first()
      await expect(sourceButton).toBeVisible()
      await expect.poll(() => page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      )).toBe(true)

      await sourceButton.focus()
      await page.keyboard.press('Enter')
      await expect.poll(() => new URL(page.url()).searchParams.get('list')).not.toBeNull()
      const sourceId = Number(new URL(page.url()).searchParams.get('list'))
      expect(sourceId).toBeGreaterThan(0)

      const detail = page.getByTestId('cbl-source-detail')
      await expect(detail.getByRole('heading', { name: SOURCE_NAME })).toBeVisible()
      await expect(page.getByRole('button', { name: 'Add to my reading lists', exact: true })).toBeVisible()

      const backLink = detail.getByRole('link', { name: 'Back to results' })
      const backHref = await backLink.getAttribute('href')
      expect(backHref).not.toBeNull()
      const backParams = new URL(backHref ?? '', 'http://localhost').searchParams
      expect(backParams.get('view')).toBe('discover')
      expect(backParams.get('q')).toBe(SOURCE_NAME)

      const firstRow = detail.getByTestId('cbl-source-entry-1')
      await expect(firstRow).toContainText('E2E Basic First #1')
      await expect(firstRow.getByText('ComicVine issue 99600101')).not.toBeVisible()
      await expect(firstRow.getByText('vol 996001010')).not.toBeVisible()
      await firstRow.getByText('Issue details').click()
      await expect(firstRow.getByText('ComicVine issue 99600101')).toBeVisible()
      await expect(firstRow.getByText('vol 996001010')).toBeVisible()

      const addButton = page.getByRole('button', { name: 'Add to my reading lists', exact: true })
      // #7112 A3: the reader-facing Add action must precede the ordered-issues
      // detail panel and its first position in DOM and reading order.
      const addBeforeOrderedIssues = await addButton.evaluate((add) => {
        const orderedDetail = document.querySelector('[data-testid="cbl-source-detail"]')
        const firstOrderedPosition = document.querySelector('[data-testid="cbl-source-entry-1"]')
        if (!orderedDetail || !firstOrderedPosition) return false
        return [orderedDetail, firstOrderedPosition].every((target) =>
          (add.compareDocumentPosition(target) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
        )
      })
      expect(addBeforeOrderedIssues).toBe(true)
      const addBox = await addButton.boundingBox()
      expect(addBox).not.toBeNull()
      expect(addBox!.height).toBeGreaterThanOrEqual(44)
      expect(addBox!.x).toBeGreaterThanOrEqual(0)
      expect(addBox!.x + addBox!.width).toBeLessThanOrEqual(layout.width + 1)
      if (layout.width < 768) {
        await expect(page.getByRole('navigation', { name: 'Mobile navigation' })).toBeVisible()
      } else {
        await expect(page.getByRole('navigation', { name: 'Desktop navigation' })).toBeVisible()
      }

      await page.goBack()
      await expectSearchParam(page, 'list', null)
      await expectSearchParam(page, 'q', SOURCE_NAME)
      await expect(search).toHaveValue(SOURCE_NAME)
      await expect(sourceButton).toBeVisible()

      await page.goForward()
      await expectSearchParam(page, 'list', String(sourceId))
      await expect(detail.getByRole('heading', { name: SOURCE_NAME })).toBeVisible()

      expect(ledger.count('GET', '/api/v2/cblSources')).toBeGreaterThanOrEqual(1)
      expect(forbiddenMutations).toEqual([])
    })
  }

  test('long Reading List offers Start reading then Continue reading and clears the mobile nav', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = globalThis.crypto.randomUUID().slice(0, 8)
    const listName = `Start Reading List ${suffix}`
    const title = `Start Reading Series ${suffix}`
    const thread = await createThread(page, {
      title,
      issues_remaining: 35,
      total_issues: 35,
    })
    const headers = await authHeaders(page)
    const issuesResponse = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
    expect(issuesResponse.ok(), await issuesResponse.text()).toBeTruthy()
    // SAFETY: the test reads only the id fields from the thread issues contract.
    const issuePayload = (await issuesResponse.json()) as { issues: Array<{ id: number }> }
    expect(issuePayload.issues).toHaveLength(35)
    const issueIds = issuePayload.issues.map((issue) => issue.id)
    const listId = await createReadingList(page, listName, 'long list reading CTA', issueIds)

    for (const layout of LAYOUTS) {
      await page.setViewportSize({ width: layout.width, height: layout.height })
      await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
      await expect(page.getByRole('heading', { name: 'Reading Lists' })).toBeVisible()
      await page.getByRole('link', { name: new RegExp(listName) }).click()
      await expect(page).toHaveURL(new RegExp(`/reading-lists/${listId}$`))

      await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
      const progress = page.getByTestId('reading-list-start-reading')
      await expect(progress).toContainText('0 of 35 read')
      await expect(progress).toContainText(`Next unread: ${title} #1`)
      const start = progress.getByRole('link', { name: 'Start reading' })
      await expect(start).toHaveAttribute('href', `/reading-lists/${listId}?view=reader`)
      // The long editor pages from both the top finder and the bottom of the list.
      await expect(page.getByLabel('Reading List navigation').getByRole('button', { name: 'Next 30' })).toBeVisible()

      const startBox = await start.boundingBox()
      expect(startBox).not.toBeNull()
      expect(startBox!.height).toBeGreaterThanOrEqual(44)
      expect(startBox!.x).toBeGreaterThanOrEqual(0)
      expect(startBox!.x + startBox!.width).toBeLessThanOrEqual(layout.width + 1)
      await expect.poll(() => page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      )).toBe(true)
    }

    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const start = page.getByRole('link', { name: 'Start reading' })
    await start.focus()
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${listId}\\?view=reader$`))
    const reader = page.getByRole('region', { name: `Read ${listName}` })
    await expect(reader).toBeVisible()
    await expect(page.getByTestId('reading-list-reader-entry')).toHaveCount(35)

    // The long reader's last row clears the persistent mobile navigation and
    // its safe-area-aware bottom offset after scrolling to the end.
    const lastRow = page.getByTestId('reading-list-reader-entry').last()
    await lastRow.scrollIntoViewIfNeeded()
    const clearance = await page.evaluate(() => {
      const rows = document.querySelectorAll<HTMLElement>('[data-testid="reading-list-reader-entry"]')
      const lastBottom = rows[rows.length - 1]?.getBoundingClientRect().bottom ?? Number.POSITIVE_INFINITY
      const navTop = document
        .querySelector<HTMLElement>('nav[aria-label="Mobile navigation"]')
        ?.getBoundingClientRect().top ?? Number.NEGATIVE_INFINITY
      return { lastBottom, navTop }
    })
    expect(clearance.navTop).toBeGreaterThan(0)
    expect(clearance.lastBottom).toBeLessThanOrEqual(clearance.navTop + 1)

    const marker = await page.request.post(`/api/v2/issues/${issueIds[0]}/read-markers`, { headers })
    expect(marker.status(), await marker.text()).toBe(204)
    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const continued = page.getByTestId('reading-list-start-reading')
    await expect(continued).toContainText('1 of 35 read')
    await expect(continued).toContainText(`Next unread: ${title} #2`)
    const continueLink = continued.getByRole('link', { name: 'Continue reading' })
    await expect(continueLink).toHaveAttribute('href', `/reading-lists/${listId}?view=reader`)
    await continueLink.click()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${listId}\\?view=reader$`))
    await expect(page.getByRole('region', { name: `Read ${listName}` })).toBeVisible()
  })

  test('an adopted partial list shows plain-language relationship evidence without leaking IDs', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = globalThis.crypto.randomUUID().slice(0, 8)
    const definitionName = `Relationship List ${suffix}`

    await openDiscover(page)
    const search = page.getByLabel('Search reading lists')
    await search.fill(SOURCE_NAME)
    await page.getByRole('button', { name: 'Search', exact: true }).click()
    const sourceButton = page.getByRole('button', { name: new RegExp(SOURCE_NAME) }).first()
    await expect(sourceButton).toBeVisible()
    await sourceButton.click()
    await expect.poll(() => new URL(page.url()).searchParams.get('list')).not.toBeNull()
    const sourceId = Number(new URL(page.url()).searchParams.get('list'))
    expect(sourceId).toBeGreaterThan(0)

    const headers = await authHeaders(page)
    const meResponse = await page.request.get('/api/v2/auth/me', { headers })
    expect(meResponse.ok(), await meResponse.text()).toBeTruthy()
    // SAFETY: the test reads only the stable numeric user id from auth/me.
    const me = (await meResponse.json()) as { id: number }
    expect(me.id).toBeGreaterThan(0)

    // The catalog has no public create operation: seed one global definition
    // linked to the ingested fixture source with only its first entry, the
    // creator's live personal original and an adoption, then ask the real
    // relationship endpoint for evidence.
    const authoredListId = Number(fixtureSql(`
      INSERT INTO custom_cbl_lists(user_id, name, mode, created_at, updated_at)
      VALUES (${me.id}, '${definitionName}', 'strict', NOW(), NOW())
      RETURNING id;
    `))
    expect(authoredListId).toBeGreaterThan(0)
    const definitionId = Number(fixtureSql(`
      INSERT INTO global_cbl_definitions(
        definition_key, name, authority_user_id, authority_custom_cbl_list_id, mode, description,
        source_cbl_source_list_id, source_content_hash, source_revision_sha
      )
      SELECT 'e2e-rel-${suffix}', '${definitionName}', ${me.id}, ${authoredListId}, 'strict',
             'partial overlap fixture', l.id, l.content_hash, l.revision_sha
      FROM cbl_source_lists l WHERE l.id = ${sourceId}
      RETURNING id;
    `))
    expect(definitionId).toBeGreaterThan(0)
    fixtureSql(`
      INSERT INTO global_cbl_definition_entries(definition_id, position, external_issue_identity_id)
      SELECT ${definitionId}, e.position - 1, e.external_issue_identity_id
      FROM cbl_source_entries e
      WHERE e.list_id = ${sourceId} AND e.external_issue_identity_id IS NOT NULL
      ORDER BY e.position
      LIMIT 1;
      INSERT INTO global_cbl_definition_adoptions(definition_id, user_id, custom_cbl_list_id, adopted_at)
      VALUES (${definitionId}, ${me.id}, ${authoredListId}, NOW());
    `)

    await page.goto(
      `/reading-lists?view=discover&q=${encodeURIComponent(definitionName)}`,
      { waitUntil: 'domcontentloaded' },
    )
    // The shared panel starts collapsed (#7355 / A2): reveal it before reading
    // its empty state or adopting rows.
    await page.getByRole('button', { name: 'Browse shared orders' }).click()
    // A followed or authored order is hidden until Include my lists. Waiting
    // for the rendered empty state proves the filtered response arrived, so
    // the zero-count assertion cannot pass before the catalog renders.
    await expect(page.getByText('No matching shared lists.')).toBeVisible()
    await expect(page.getByRole('article', { name: definitionName })).toHaveCount(0)
    // The box follows the URL, which the router updates in a transition, so
    // assert the state after the click and not in the same tick as check() does.
    await page.getByLabel('Include my lists').click()
    await expect(page.getByLabel('Include my lists')).toBeChecked()
    const card = page.getByRole('article', { name: definitionName })
    await expect(card).toBeVisible()
    // The seeded adoption row makes this followed; "Created by you" needs none (#7356).
    await expect(card).toContainText('Following')
    await expect(card).not.toContainText('Created by you')
    await expect(card.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', `/reading-lists/${authoredListId}`)
    await expect(card.getByRole('button', { name: /Adopt|Remove/ })).toHaveCount(0)
    const adoptionResponse = await page.request.post(`/api/v2/globalCblDefinitions/${definitionId}/adoptions`, { headers })
    expect(adoptionResponse.ok(), await adoptionResponse.text()).toBe(true)
    // The adopt response is decoded as JSON and narrowed with runtime checks:
    // the list id is read only after it proves to be a positive safe integer.
    const adoptionBody: unknown = await adoptionResponse.json()
    const rawListId = isObject(adoptionBody) ? adoptionBody.custom_cbl_list_id : null
    const listId = isNumber(rawListId) ? rawListId : Number.NaN
    expect(Number.isSafeInteger(listId) && listId > 0).toBe(true)
    await page.reload({ waitUntil: 'domcontentloaded' })
    const followedCard = page.getByRole('article', { name: definitionName })
    await expect(followedCard).toContainText('Following')
    await expect(followedCard.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', `/reading-lists/${listId}`)

    const ledger = startRequestLedger(page)
    await page.goto(
      `/reading-lists?view=discover&q=${encodeURIComponent(SOURCE_NAME)}&list=${sourceId}`,
      { waitUntil: 'domcontentloaded' },
    )
    const notice = page.getByTestId('cbl-adoption-relationships')
    await expect(notice).toBeVisible()
    await expect(notice).toContainText(`Your existing list “${definitionName}”`)
    await expect(notice).toContainText('Adaptation · partial overlap')
    await expect(notice).toContainText('1 shared in order')
    await expect(notice).toContainText('1 source-only')
    await expect(notice).toContainText('Nothing is linked or replaced automatically.')
    await expect(notice).not.toContainText(`#${listId}`)
    await expect(notice).not.toContainText('Reading List #')
    await expect(notice.getByRole('link', { name: `Review “${definitionName}”` }))
      .toHaveAttribute('href', `/reading-lists/${listId}`)

    const detail = page.getByTestId('cbl-source-detail')
    await expect(detail.getByTestId('cbl-source-relationships')).toContainText(definitionName)
    await expect(detail.getByTestId('cbl-source-relationships')).toContainText('partial overlap')
    const firstRow = detail.getByTestId('cbl-source-entry-1')
    await expect(firstRow.getByText('ComicVine issue 99600101')).not.toBeVisible()
    const addButton = page.getByRole('button', { name: 'Add to my reading lists', exact: true })
    await expect(addButton).toBeEnabled()

    await addButton.click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toContainText(`Add ${SOURCE_NAME} to a new Reading List you own?`)
    await expect(dialog).not.toContainText('Reading List #')
    await expect(dialog).not.toContainText(`#${listId}`)
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(dialog).toBeHidden()

    await expect(ledger.count('POST', `/api/v2/reading-lists/${sourceId}/adoption-commits`)).toBe(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
  })

  test('reader-facing source labels fall back safely while source targets and finder links stay correct', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = globalThis.crypto.randomUUID().slice(0, 8)
    const friendlySearch = `e2e-fallback-${suffix}`
    const friendlyLabel = `Fallback Run ${suffix}`
    const friendlyName = '[Marvel] [2024]'
    const friendlyPath = `Marvel/Events/${friendlySearch}/[Marvel] [2024] ${friendlyLabel}.cbl`
    const fallbackSearch = `e2e-mirror-${suffix}`
    const fallbackName = '[DC] [2025]'
    const fallbackPath = `/mnt/bigdata/${fallbackSearch}/CBL-ReadingLists`
    const revision = `rev-${suffix}`
    const repository = `cbl-e2e-${suffix}`

    // The shared catalog has no public create operation: seed one active source
    // with only metadata-tag names and one with a raw mirror path so both the
    // friendly filename fallback and the plain "CBL source" fallback render.
    const [friendlyId, fallbackId] = fixtureSql(`
      INSERT INTO cbl_sources(repository, revision_sha, synced_at, created_at, updated_at)
      VALUES ('${repository}', '${revision}', now(), now(), now());
      INSERT INTO cbl_source_lists(source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
      SELECT id, '${friendlyPath}', '${friendlyName}', 1, 'hash-friendly-${suffix}', '${revision}', true, now(), now()
      FROM cbl_sources WHERE repository = '${repository}'
      RETURNING id;
      INSERT INTO cbl_source_lists(source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
      SELECT id, '${fallbackPath}', '${fallbackName}', 0, 'hash-fallback-${suffix}', '${revision}', true, now(), now()
      FROM cbl_sources WHERE repository = '${repository}'
      RETURNING id;
    `).split('\n').map(Number)
    expect(friendlyId).toBeGreaterThan(0)
    expect(fallbackId).toBeGreaterThan(0)
    fixtureSql(`
      INSERT INTO cbl_source_entries(list_id, position, series_name, issue_number, external_issue_identity_id, created_at)
      SELECT ${friendlyId}, 0, 'E2E Basic First', '1', id, now()
      FROM external_identities
      WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '99600101'
      LIMIT 1;
    `)

    const ledger = startRequestLedger(page)
    await openDiscover(page)
    const search = page.getByLabel('Search reading lists')

    // Friendly title fallback from the source filename; raw directory, metadata
    // tags and the .cbl extension stay out of the results.
    await search.fill(friendlySearch)
    await search.press('Enter')
    await expectSearchParam(page, 'q', friendlySearch)
    const friendlyResults = page.getByTestId('cbl-browse-results')
    await expect(friendlyResults).toBeVisible()
    const friendlyButton = friendlyResults.getByRole('button', { name: new RegExp(friendlyLabel) })
    await expect(friendlyButton).toBeVisible()
    for (const leaked of ['Marvel/Events', friendlySearch, '.cbl', '[Marvel]', '[2024]']) {
      await expect(friendlyResults).not.toContainText(leaked)
    }
    await friendlyButton.click()
    await expectSearchParam(page, 'list', String(friendlyId))
    const friendlyDetail = page.getByTestId('cbl-source-detail')
    await expect(friendlyDetail.getByRole('heading', { name: friendlyLabel })).toBeVisible()
    await expect(friendlyDetail.getByText('Marvel/Events', { exact: false })).not.toBeVisible()
    const friendlyBack = friendlyDetail.getByRole('link', { name: 'Back to results' })
    const friendlyBackHref = await friendlyBack.getAttribute('href')
    expect(friendlyBackHref).not.toBeNull()
    const friendlyBackParams = new URL(friendlyBackHref ?? '', 'http://localhost').searchParams
    expect(friendlyBackParams.get('view')).toBe('discover')
    expect(friendlyBackParams.get('q')).toBe(friendlySearch)
    expect(friendlyBackParams.get('list')).toBeNull()
    await friendlyBack.click()
    await expectSearchParam(page, 'list', null)
    await expectSearchParam(page, 'q', friendlySearch)

    // Plain "CBL source" fallback when the declared name has only metadata tags
    // and the stored path is the mirror directory alone.
    await expect(friendlyResults).toBeVisible()
    await search.fill(fallbackSearch)
    await search.press('Enter')
    await expectSearchParam(page, 'q', fallbackSearch)
    const fallbackResults = page.getByTestId('cbl-browse-results')
    await expect(fallbackResults).toBeVisible()
    const fallbackButton = fallbackResults.getByRole('button', { name: /Shared reading list/ })
    await expect(fallbackButton).toBeVisible()
    await expect(fallbackButton).toContainText('Shared reading list')
    for (const leaked of ['/mnt/bigdata', fallbackSearch, 'CBL-ReadingLists', '[DC]', '[2025]', '.cbl']) {
      await expect(fallbackResults).not.toContainText(leaked)
    }
    await fallbackButton.click()
    await expectSearchParam(page, 'list', String(fallbackId))
    const fallbackDetail = page.getByTestId('cbl-source-detail')
    await expect(fallbackDetail.getByRole('heading', { name: 'Shared reading list', exact: true })).toBeVisible()
    for (const leaked of ['/mnt/bigdata', fallbackSearch, 'CBL-ReadingLists', '[DC]', '[2025]', '.cbl']) {
      await expect(fallbackDetail).not.toContainText(leaked)
    }
    const fallbackBack = fallbackDetail.getByRole('link', { name: 'Back to results' })
    const fallbackBackHref = await fallbackBack.getAttribute('href')
    expect(fallbackBackHref).not.toBeNull()
    const fallbackBackParams = new URL(fallbackBackHref ?? '', 'http://localhost').searchParams
    expect(fallbackBackParams.get('view')).toBe('discover')
    expect(fallbackBackParams.get('q')).toBe(fallbackSearch)
    expect(fallbackBackParams.get('list')).toBeNull()

    // The Reading List finder uses the same reader-facing fallback label and
    // keeps its link pointed at the seeded source list ID.
    const thread = await createThread(page, {
      title: `Fallback Finder ${suffix}`,
      issues_remaining: 1,
      total_issues: 1,
    })
    const issueId = await getFirstIssueId(page, thread.id)
    await confirmComicVineIssue(page, issueId, 99600101)
    const listName = `Fallback Finder List ${suffix}`
    const listId = await createReadingList(page, listName, 'source fallback browser check', [issueId])
    await page.goto(`/reading-lists/${listId}?view=reader`, { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('region', { name: `Read ${listName}` })).toBeVisible()
    await page.getByTestId('cbl-reading-list-open').click()
    const finderResults = page.getByTestId('cbl-reading-list-results')
    await expect(finderResults).toBeVisible()
    const finderRow = finderResults.getByTestId(`cbl-reading-list-${friendlyId}`)
    await expect(finderRow).toBeVisible()
    await expect(finderRow.getByRole('heading', { name: friendlyLabel })).toBeVisible()
    await expect(finderRow.getByRole('link', { name: `View source list: ${friendlyLabel}` }))
      .toHaveAttribute('href', `/cbl-sources?list=${friendlyId}`)
    for (const leaked of ['Marvel/Events', friendlySearch, '.cbl', '[Marvel]', '[2024]']) {
      await expect(finderRow).not.toContainText(leaked)
    }

    await expect.poll(() => ledger.count('GET', `/api/v2/cblSources/${friendlyId}`)).toBeGreaterThanOrEqual(1)
    await expect.poll(() => ledger.count('GET', `/api/v2/cblSources/${fallbackId}`)).toBeGreaterThanOrEqual(1)
    await expect.poll(() => ledger.count('GET', `/api/v2/reading-lists/${listId}/cblCandidates`)).toBeGreaterThanOrEqual(1)
  })
})
