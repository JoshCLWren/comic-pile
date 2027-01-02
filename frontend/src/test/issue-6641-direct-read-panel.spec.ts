/**
 * #6641: the exact owned issue's cover-forward detail.
 *
 * One serial group seeds a single thread with distinct unread/read/rated
 * issues and exercises the same exact issue id through the existing Queue and
 * Roll entrypoints. Provider and card reads are intercepted per issue so each
 * degraded state is attributable to one id instead of a blanket stub, and
 * direct writes go to the real backend.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread, SELECTORS, waitForQueueReady } from './helpers'
import {
  apiHeaders,
  BLOCKED_TITLE,
  createThreadWithIssues,
  installCardsFailureOnce,
  installProviderRoutes,
  listIssues,
  openQueueManualRead,
  openRollManualRead,
  press,
  providerMetadata,
  selectOwnedIssue,
  setSharedRun,
  sharedRun,
  signIn,
  THREAD_TITLE,
  UNRELATED_TITLE,
} from './directReadRunSupport'

test.describe.serial('#6641 shared direct-read run', () => {
  test('seeds one thread with distinct unread, read and rated issues', async ({ request }) => {
    const suffix = `${Date.now()}_${process.pid}`
    const username = `dr6641_${suffix}`
    const password = 'TestPass123!'
    const registered = await request.post('/api/v2/auth/register', {
      data: { username, email: `${username}@example.com`, password },
    })
    expect(registered.ok(), await registered.text()).toBeTruthy()
    const loggedIn = await request.post('/api/v2/auth/login', { data: { username, password } })
    expect(loggedIn.ok(), await loggedIn.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked login succeeded, and this test reads only the access_token field from its response body.
    const { access_token: token } = (await loggedIn.json()) as { access_token: string }
    const headers = await apiHeaders(request, token)

    const threadId = await createThreadWithIssues(request, headers, THREAD_TITLE, 3)
    const unrelatedThreadId = await createThreadWithIssues(request, headers, UNRELATED_TITLE, 1)
    const blockerThreadId = await createThreadWithIssues(request, headers, 'Blocker Run', 1)
    const blockedThreadId = await createThreadWithIssues(request, headers, BLOCKED_TITLE, 1)
    const unrelatedIssues = await listIssues(request, headers, unrelatedThreadId)
    const blockerIssues = await listIssues(request, headers, blockerThreadId)
    const blockedIssues = await listIssues(request, headers, blockedThreadId)
    // Thread-level dependencies are retired: the last issue of the source
    // thread blocks the first issue of the target thread.
    const dependency = await request.post('/api/v2/dependencies/', {
      headers,
      data: {
        source_type: 'issue',
        source_id: blockerIssues[0].id,
        target_type: 'issue',
        target_id: blockedIssues[0].id,
      },
    })
    expect(dependency.ok(), await dependency.text()).toBeTruthy()

    const issues = await listIssues(request, headers, threadId)
    expect(issues).toHaveLength(3)
    // Distinct state in one thread: #2 is read with an exact rating while #1
    // and #3 stay unread.
    const rated = await request.patch(`/api/v2/issues/${issues[1].id}`, {
      headers,
      data: {
        source: 'direct',
        status: 'read',
        rating: 4.5,
        idempotency_key: `spec-6641-${issues[1].id}`,
      },
    })
    expect(rated.ok(), await rated.text()).toBeTruthy()

    setSharedRun({
      token,
      threadId,
      issues,
      unrelatedThreadId,
      unrelatedIssueId: unrelatedIssues[0].id,
      blockedThreadId,
      blockedIssueId: blockedIssues[0].id,
      blockerThreadId,
      blockerIssueId: blockerIssues[0].id,
    })
  })

  test('opens the same exact issue from Queue and Roll with identical evidence', async ({ page }) => {
    const shared = sharedRun()
    await signIn(page, shared.token)
    const requests = await installProviderRoutes(page, new Map([
      [shared.issues[0].id, { metadata: providerMetadata('1') }],
      [shared.issues[1].id, { metadata: providerMetadata('2', { series_name: null, publisher: null, image_url: null, creators: [] }) }],
      [shared.issues[2].id, { metadata: providerMetadata('3') }],
    ]))

    const queuePanel = await openQueueManualRead(page, THREAD_TITLE)
    await expect(queuePanel.getByTestId('direct-read-series-publisher')).toHaveText('Saga · Image Comics · #1')
    const queueIssueId = requests.at(-1)
    expect(queueIssueId).toBeDefined()

    await page.getByTestId('queue-issue-sheet').getByRole('button', { name: 'Close modal' }).click()
    await expect(queuePanel).toHaveCount(0)

    const rollPanel = await openRollManualRead(page, THREAD_TITLE)
    // The Roll manual selection presents the same workspace as a rolled
    // result (#8285); the Queue keeps the cover-forward layout.
    await expect(rollPanel.getByTestId('rating-pillars-grid')).toBeVisible()
    await expect(rollPanel.getByTestId('comic-header-title')).toHaveText(`${THREAD_TITLE} #1`)
    // The same exact owned issue is opened from both entrypoints.
    expect(requests.at(-1)).toBe(queueIssueId)
  })

  test('degrades missing art, identity, credits and history with scoped retry', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    const shared = sharedRun()
    // These are the intentional degraded reads this case asserts, not app
    // regressions: the provider and card stubs answer 400 once.
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 400 (Bad Request)' },
      { category: 'console', message: 'API Error:' },
      { category: 'console', message: 'API Validation Error Details' },
    )
    const third = shared.issues[2]
    await signIn(page, shared.token)
    const providerRequests = await installProviderRoutes(page, new Map([
      [shared.issues[0].id, { metadata: providerMetadata('1') }],
      [third.id, { metadata: providerMetadata('3'), failFirst: true }],
    ]))
    const cardBatches = await installCardsFailureOnce(page, third.id)

    const panel = await openQueueManualRead(page, THREAD_TITLE)
    await selectOwnedIssue(page, third.issue_number)

    await expect(panel.getByText(/Could not load comic details/)).toBeVisible()
    await expect(panel.getByText(/History unavailable/)).toBeVisible()
    // Identity is absent for an unmapped issue: the mapping stays actionable
    // instead of pretending a confirmed link.
    await expect(panel.getByTestId('comic-mapping-status')).toHaveText('Not matched')
    await expect(panel.getByTestId('comic-mapping-map')).toBeVisible()
    // Missing provider art keeps the stable cover placeholder and the direct
    // actions; history is unknown, not empty.
    await expect(panel.getByTestId('direct-read-issue-cover').getByTestId('comic-issue-cover-placeholder')).toBeVisible()
    await expect(panel.getByRole('button', { name: 'Read now', exact: true })).toBeEnabled()
    await expect(panel.getByText('No personal reading activity yet.')).toHaveCount(0)

    await press(panel.getByRole('button', { name: 'Retry details' }))
    await expect(panel.getByText(/History unavailable/)).toHaveCount(0)

    await press(panel.getByRole('button', { name: 'Retry comic details' }))
    await expect(panel.getByTestId('direct-read-series-publisher')).toHaveText('Saga · Image Comics · #3')
    await expect(panel.getByText('Fiona Staples')).toBeVisible()

    // Every retry stayed scoped to the selected issue: two provider reads and
    // two single-issue card batches, none for the read issue #2.
    expect(providerRequests.filter((id) => id === third.id)).toHaveLength(2)
    expect(cardBatches.filter((ids) => ids[0] === third.id)).toEqual([[third.id], [third.id]])
    expect(providerRequests).not.toContain(shared.issues[1].id)
  })

  test('renders a read issue with its saved rating and tolerable missing art', async ({ page }) => {
    const shared = sharedRun()
    const second = shared.issues[1]
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map([
      [second.id, { metadata: providerMetadata('2', { series_name: null, publisher: null, image_url: null, creators: [] }) }],
    ]))

    const panel = await openQueueManualRead(page, THREAD_TITLE)
    await selectOwnedIssue(page, second.issue_number)

    await expect(panel.getByTestId('direct-read-series-publisher')).toHaveText(`${THREAD_TITLE} · #2`)
    await expect(panel.getByTestId('comic-issue-cover-placeholder')).toBeVisible()
    await expect(panel.getByText('Fiona Staples')).toHaveCount(0)
    const history = panel.getByTestId('direct-read-issue-history')
    await expect(history.getByText('Read', { exact: true })).toBeVisible()
    await expect(history.getByText('4.5', { exact: true })).toBeVisible()
    await expect(panel.getByRole('button', { name: 'Edit rating', exact: true })).toBeEnabled()
  })

  test('cancelling a mapping change leaves provider evidence unchanged', async ({ page }) => {
    const shared = sharedRun()
    const first = shared.issues[0]
    const writes: string[] = []
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map([[first.id, { metadata: providerMetadata('1') }]]))
    await page.route('**/api/v2/issues/cards', async (route) => {
      // SAFETY: Playwright route body is the JSON sent by the app under test, and this intercept targets the cards batch that posts its typed issue_ids array.
      const body = route.request().postDataJSON() as { issue_ids?: number[] }
      if (body.issue_ids?.length === 1 && body.issue_ids[0] === first.id) {
        return route.fulfill({
          json: {
            items: [{
              issue_id: first.id,
              thread_id: shared.threadId,
              thread_title: THREAD_TITLE,
              issue_number: first.issue_number,
              status: 'unread',
              rating: null,
              mapping_state: 'confirmed',
              has_confirmed_identity: true,
              comicvine_issue_id: '555',
              cover_image_url: null,
            }],
          },
        })
      }
      return route.continue()
    })
    await page.route('**/api/v2/comicvine/issues/*/identity*', async (route) => {
      const request = route.request()
      if (request.method() !== 'GET') {
        writes.push(`${request.method()} ${new URL(request.url()).pathname}`)
      }
      return route.continue()
    })
    // Opening the mapping dialog searches the series; keep that deterministic
    // and independent of a live ComicVine key.
    await page.route('**/api/v2/comicvine/search/series*', async (route) => {
      return route.fulfill({
        json: {
          query: THREAD_TITLE,
          results: [],
          total_available: 0,
          offset: 0,
          limit: 10,
          has_more: false,
          next_offset: null,
        },
      })
    })

    const panel = await openQueueManualRead(page, THREAD_TITLE)
    await expect(panel.getByTestId('comic-mapping-status')).toHaveText('Matched')
    const before = await panel.getByTestId('direct-read-series-publisher').innerText()

    await press(panel.getByTestId('comic-mapping-change'))
    // The phone issue sheet is a dialog too, so name the mapping one.
    const mappingDialog = page.getByRole('dialog', { name: 'Find ComicVine Match' })
    await expect(mappingDialog).toBeVisible()
    await mappingDialog.getByRole('button', { name: 'Close modal' }).click()
    await expect(mappingDialog).toHaveCount(0)

    await press(panel.getByTestId('comic-mapping-remove'))
    const removeDialog = page.getByTestId('remove-comicvine-mapping-dialog')
    await expect(removeDialog).toBeVisible()
    await removeDialog.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(removeDialog).toHaveCount(0)

    await expect(panel.getByTestId('comic-mapping-status')).toHaveText('Matched')
    expect(await panel.getByTestId('direct-read-series-publisher').innerText()).toBe(before)
    expect(writes).toEqual([])
  })

  test('direct actions stay available on a blocked thread and leave the blocker unread', async ({ page }) => {
    const shared = sharedRun()
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map([[shared.blockedIssueId, { metadata: providerMetadata('1') }]]))

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: BLOCKED_TITLE })
    await row.getByRole('button', { name: `Show details for ${BLOCKED_TITLE}` }).click()
    await expect(row.getByTestId('queue-thread-blocked-detail')).toBeVisible()
    await row.getByRole('button', { name: 'Read & Rate', exact: true }).click()
    const panel = page.getByTestId('direct-read-issue-panel')
    await expect(panel).toBeVisible()

    await press(panel.getByRole('button', { name: 'Read now', exact: true }))
    const slider = panel.getByRole('slider')
    await slider.focus()
    await page.keyboard.press('ArrowRight')
    const write = page.waitForResponse(
      (response) => response.url().includes(`/api/v2/issues/${shared.blockedIssueId}`)
        && response.request().method() === 'PATCH',
    )
    await press(panel.getByRole('button', { name: 'Mark read & save' }))
    expect((await write).ok()).toBeTruthy()
    await expect(panel.getByTestId('direct-read-issue-history').getByText('Read', { exact: true })).toBeVisible()

    const headers = await authHeaders(page)
    const blocker = await page.request.get(`/api/v2/threads/${shared.blockerThreadId}/issues`, { headers })
    expect(blocker.ok(), await blocker.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked the thread-issues list succeeded, and this test reads only each issue's status field.
    const blockerIssues = (await blocker.json()) as { issues: Array<{ status: string }> }
    expect(blockerIssues.issues[0].status).toBe('unread')
  })

  test('an exact rating survives reload without touching unrelated read or queue state', async ({ page }) => {
    const shared = sharedRun()
    const third = shared.issues[2]
    const writes: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'PATCH' && request.url().includes('/api/v2/issues/')) {
        writes.push(request.url())
      }
    })
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map([[third.id, { metadata: providerMetadata('3') }]]))

    const panel = await openQueueManualRead(page, THREAD_TITLE)
    const headers = await authHeaders(page)
    const threadsBefore = await page.request.get('/api/v2/threads?page_size=200', { headers })
    expect(threadsBefore.ok(), await threadsBefore.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked the threads list succeeded, and this test reads only each thread's numeric id for the order comparison.
    const orderBefore = ((await threadsBefore.json()) as { threads: Array<{ id: number }> }).threads.map((thread) => thread.id)

    await selectOwnedIssue(page, third.issue_number)
    await press(panel.getByRole('button', { name: 'Read now', exact: true }))
    const slider = panel.getByRole('slider')
    await slider.focus()
    await page.keyboard.press('ArrowRight')
    await page.keyboard.press('ArrowRight')
    await page.keyboard.press('ArrowRight')
    // Cancel a conflicting draft first: no write and no changed evidence.
    await press(panel.getByRole('button', { name: 'Cancel', exact: true }))
    expect(writes).toEqual([])
    await expect(panel.getByTestId('direct-read-issue-history').getByText('No personal reading activity yet.')).toBeVisible()

    await press(panel.getByRole('button', { name: 'Read now', exact: true }))
    await panel.getByRole('slider').focus()
    await page.keyboard.press('ArrowRight')
    const write = page.waitForResponse(
      (response) => response.url().includes(`/api/v2/issues/${third.id}`)
        && response.request().method() === 'PATCH',
    )
    await press(panel.getByRole('button', { name: 'Mark read & save' }))
    expect((await write).ok()).toBeTruthy()
    await expect(panel.getByTestId('direct-read-issue-history').getByText('Read', { exact: true })).toBeVisible()

    await page.reload({ waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    await page.locator(SELECTORS.threadList.threadItem).filter({ hasText: THREAD_TITLE })
      .getByRole('button', { name: 'Read & Rate', exact: true }).click()
    await selectOwnedIssue(page, third.issue_number)
    const history = page.getByTestId('direct-read-issue-history')
    await expect(history.getByText('Read', { exact: true })).toBeVisible()
    // An unrated issue starts empty, so one arrow press from the seed of 3 saves 3.5 (#7506).
    await expect(history.getByText('3.5', { exact: true })).toBeVisible()

    const threadsAfter = await page.request.get('/api/v2/threads?page_size=200', { headers })
    expect(threadsAfter.ok(), await threadsAfter.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked the threads list succeeded, and this test reads only each thread's numeric id for the order comparison.
    const orderAfter = ((await threadsAfter.json()) as { threads: Array<{ id: number }> }).threads.map((thread) => thread.id)
    expect(orderAfter).toEqual(orderBefore)
    const unrelated = await page.request.get(`/api/v2/threads/${shared.unrelatedThreadId}/issues`, { headers })
    expect(unrelated.ok(), await unrelated.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked the thread-issues list succeeded, and this test reads only the first issue's status field.
    expect(((await unrelated.json()) as { issues: Array<{ status: string }> }).issues[0].status).toBe('unread')
    const second = await page.request.get(`/api/v2/threads/${shared.threadId}/issues`, { headers })
    expect(second.ok(), await second.text()).toBeTruthy()
    // SAFETY: the ok assertion above checked the thread-issues list succeeded, and this test reads only the second issue's status field.
    const secondIssue = ((await second.json()) as { issues: Array<{ status: string }> }).issues[1]
    expect(secondIssue.status).toBe('read')
  })

  test('mobile stacks the exact full-width actions without horizontal overflow', async ({ page }) => {
    const shared = sharedRun()
    await page.setViewportSize({ width: 390, height: 844 })
    await signIn(page, shared.token)
    await installProviderRoutes(page, new Map([[shared.issues[0].id, { metadata: providerMetadata('1') }]]))

    const panel = await openQueueManualRead(page, THREAD_TITLE)
    const boxes = await Promise.all([
      panel.getByTestId('direct-read-issue-title').boundingBox(),
      panel.getByTestId('direct-read-issue-cover').boundingBox(),
      panel.getByTestId('direct-read-issue-actions').boundingBox(),
    ])
    const [title, cover, actions] = boxes
    expect(title).not.toBeNull()
    expect(cover).not.toBeNull()
    expect(actions).not.toBeNull()
    expect(title!.y).toBeLessThan(cover!.y)
    expect(cover!.y).toBeLessThan(actions!.y)
    expect(cover!.width / cover!.height).toBeGreaterThan(0.6)
    expect(cover!.width / cover!.height).toBeLessThan(0.72)

    // Every direct action spans the action row and they stack in order. Read all
    // the boxes in one frame: the panel slides up as it opens, so boxes read one
    // after another are not in the same place.
    const { row, buttons } = await panel.getByTestId('comic-issue-actions').evaluate((element) => {
      const read = (node: Element) => {
        const { y, width, height } = node.getBoundingClientRect()
        return { y, width, height }
      }
      return { row: read(element), buttons: Array.from(element.querySelectorAll('button'), read) }
    })
    expect(buttons.length).toBeGreaterThan(0)
    let previousBottom = row.y
    for (const box of buttons) {
      expect(box.width).toBeGreaterThan(row.width - 2)
      expect(box.y).toBeGreaterThanOrEqual(previousBottom - 1)
      previousBottom = box.y + box.height
    }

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

    const close = page.getByTestId('queue-issue-sheet').getByRole('button', { name: 'Close modal' })
    await close.focus()
    await page.keyboard.press('Enter')
    await expect(panel).toHaveCount(0)

    // The close control is a different element from the opener; focus must go
    // back to the control the reader used to reach the panel, not document.body.
    await expect(open).toBeFocused()
  })

  test('Roll cancel returns focus to the candidates trigger that opened the reader', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, { title: 'Roll Focus Origin', issues_remaining: 2, total_issues: 2 })
    const panel = await openRollManualRead(page, 'Roll Focus Origin')

    const trigger = page.getByTestId('roll-candidates-trigger')
    const cancel = panel.getByTestId('cancel-roll')
    await expect(cancel).toBeVisible()
    await cancel.click()
    await expect(panel).toHaveCount(0)

    await expect(trigger).toBeFocused()
  })
})
